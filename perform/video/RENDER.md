# RENDER.md: the show-video renderer (Cinematographer)

Code: `mac/Sources/Summit/Lighting/Video/Render/` (types prefixed `SVR`). Sampler FFI: `perform/ffi/src/lighting_video.rs`.

Status: implemented against EDL v1 (`EDL.md`). Measurements and stills: section 7.

## 1. What it does

Given (show, venue, EDL, settings) it renders the frame for exact track time `t`, offscreen, deterministically:

- No wall clock anywhere. A frame depends only on (show, venue, EDL, settings, frame index). Frames can be rendered in any order, re-rendered, or split across jobs, and come out bit-identical on the same machine.
- No engine, no lighting system, no DMX. The show is evaluated in memory by `pe_light_sample_show`. Show and venue files are only read.
- Output is an IOSurface-backed `CVPixelBuffer` from a pool, ready for `VTCompressionSessionEncodeFrame` without a copy.

## 2. Swift API (for the Producer)

```swift
let show  = try SVRShow(path: showJSONPath, venue: nil)          // nil = the show's venue, else MAIN
let json  = try SVRShow.direct(showPath: showJSONPath, style: "festival", highlightSeconds: nil)   // the Director, in process (pe_video_direct)
let edl   = try SVREDL.decode(json)                              // or SVREDL.load(path:) for a stored EDL
var s     = SVRSettings.preset(.p1080, fps: 120)                 // .p1080 / .p2160; fps 120 or 60
s.pixelFormat = .yuv420_10                                       // .bgra8 | .rgb10 | .yuv420_10 | .yuv422_10
s.photosensitiveSafe = false
let r = try SVRRenderer(show: show, edl: edl, settings: s)

let pb: CVPixelBuffer = try r.renderFrame(at: 12.5)              // program time in seconds; any t, any order
let pb2 = try r.renderFrame(index: 1500)                         // program time = index / fps

for f in r.frames(in: 0..<r.frameCount) {                        // batch iterator (lazy Sequence)
    // f.index, f.time (CMTime, timescale = fps * 100), f.pixelBuffer
    // hand f.pixelBuffer to VideoToolbox; drop it and the pool recycles it
}
r.releaseResources()                                             // GPU memory back to zero
```

- `renderFrame` is synchronous: when it returns, the GPU has finished and the buffer is complete.
- One renderer = one thread at a time. Use one renderer per job.
- Pixel buffers carry colour attachments: BT.709 primaries, sRGB transfer for RGB formats, BT.709 matrix for YCbCr (video range).
- `SVRRenderer.frameHash(_:)` gives the SHA-256 of a buffer's visible pixels (determinism tests).
- `r.stats`: frames rendered, seconds of GPU and wall time, peak GPU bytes held.
- `r.frameCount` = program duration × fps. Audio is the Producer's: `edl.audio` lists the track segments (program time → track time, with fades).
- `r.strobeGuard.peakRateHz` / `.limitedSeconds`: what the strobe limiter found (for the job's "why" view).

## 3. World and camera

Coordinates are the engine's: metres, **x right (seen from the audience), y up, z towards the audience**; the origin is the centre of the stage line on the floor.

The room (`VizScene` plus the film's rear wall): floor y = 0, ceiling y = 4.8, walls x = ±9, back wall z = −3.2, rear wall z = 16. DJ booth at z ≈ −1.05, truss span at y = 4.0, z = 0.9, towers at x = ±6.2. Fixtures sit where the venue file puts them. The crowd stands in x ∈ [−7, 7], z ∈ [3.6, 14.5], heads at 1.55 to 1.9 m, raised hands to about 2.4 m, and steps aside to leave 0.8 m around any camera below 2.4 m.

`Summit --video-info <show.json>` prints bounds, fixtures (position, aim), crowd area, anchors and sections as JSON.

The camera is a real one: position, look-at, focal length in mm on a 36 mm wide sensor, f-number, focus distance in metres, roll in degrees (positive = horizon clockwise). Depth of field follows the thin-lens formula from those values (circle of confusion capped at 2 % of the frame width), with a 7-blade aperture shape.

## 4. EDL v1 as implemented

The decoder (`SVREDL.decode`) reads `EDL.md` version 1 and nothing else. Evaluation is a port of the Director's reference:

- `timing` → `u`: monotone cubic (Fritsch–Carlson) with `rest` keys; `keys` → camera: linear or uniform Catmull-Rom; shake from explicit phases. Checked against `director/testdata/camera_vectors.json`: `Summit --video-check-camera` (171 rows, worst error 2e-17).
- **Two clocks.** The frame index is program time. The camera, shake, transitions, haze drift and grain run on program time. The lights, the strobe limiter's envelope and the crowd's beat run on `show_ms_at(t)`, so the hang slows the show and the hyperlapse speeds it up. Each sub-frame of the shutter samples its own show time, so motion blur follows the ramp.
- Transitions: `cut`, `match_cut`, `dissolve` (both shots rendered and blended in linear light), `flash_white` (¼ attack, ¾ decay), `dip_black`, `whip` (directional blur and slide towards the incoming camera's x), `fade_in`, `fade_out`.
- `look`: `exposure` in stops, `haze` and `crowd` as multipliers of the settings, `wet_floor` 0…1 absolute. A shot's `look` replaces the film's. Crowd density is fixed per renderer (film look); per shot it only switches the crowd off at 0.
- Not drawn by the renderer: `overlays` (the Producer's), `rig.foreground` (the crowd is always there), `rig.fixture`.

Notes for the Director, from looking at frames:
- `top_down` at y = 4.55 with 14 mm sees the crowd from straight above, where simple figures read worst; a tighter lens or a frame that ends before the crowd line would look better. The truss crossing the frame is fine.
- People directly front-lit by white bars are the weakest thing in the picture; shots that keep the crowd as a silhouette against the beams (`crowd_pov`, `dutch_drop`, `hero_wide`) are the strongest.

## 5. Picture

Per sub-frame: planar floor reflection (scene and haze from the mirrored camera, half resolution, blurred by wetness) → geometry at 4× MSAA in HDR → beams in haze at half resolution (12 jittered steps per light, three-octave drifting noise, forward-scattering phase, clipped to the room) → depth-aware upsample, aerial haze, circle of confusion → depth of field (56-tap gather in the aperture's shape, spiral turned per sub-frame) → lens flares (glow, diffraction spikes, anamorphic streak, ghosts; occluded by depth) → accumulation. Per frame: 7-level bloom and veiling glare, whip blur, flash, exposure, AgX (or ACES) tonemap, vignette, grain, dither, sRGB encode, then BGRA8 / 10-bit RGB directly into the pixel buffer or a BT.709 video-range conversion into the two planes of `x420` / `x422`.

- Motion blur: `temporalSamples` sub-frames across a 180° shutter (6 at 120 fps, 10 at 60 fps), each with its own camera, lights, crowd pose and sub-pixel jitter, so it is also the anti-aliasing and makes haze and bokeh converge.
- Temporal stability: the sampling patterns that shape the image (pixel jitter, bokeh spiral) repeat every frame; only haze integration jitter, grain and dither change per frame, seeded by the frame index.
- Pixel bars: per-cell colours come from the sampler (`PELightCellF`) and light the bar's own segments; the bar's wash light takes the average of its cells.
- Crowd: about 330 instanced figures with a DJ; bounce and sway on the show's beat, arms up when the section's energy passes each person's threshold.

## 6. Strobe safety

`SVRStrobeGuard` scans the track range the film uses at 240 Hz before rendering (well under a second), per fixture and for the rig as a whole.

- Normal: where flashing is faster than `strobeCapHz` (default 10), the fixture keeps its envelope and is gated at the cap rate, in unison, on program time.
- Photosensitive-safe: the cap is 2.5 per second and the gate is a raised cosine of half depth; `flash_white` drops to 40 %.
- In a hyperlapse (show running faster than 1.25×, fully by 2×) fixtures hold their envelope, because every chase would otherwise become a strobe.
- `Summit --video-check` measures flashes per second (WCAG 2.3.1 general flash) in rendered frames for both modes.

## 7. Measured (M4 Pro, 24 GB, 2026-12-18, debug build, other teams' jobs running)

Film: `director/samples/fine-day-anthem.hype.highlight30.json` on the stored show `8b6ac8ed59da42b4` (venue MAIN), 29.6 s, 19 shots.

| output | sub-frames | render speed | 3.5 min track takes | process memory (peak) | GPU memory |
|---|---|---|---|---|---|
| 1080p, 120 fps, x420 10-bit | 6 | 11.6 to 13.0 frames/s (3,547 frames, whole film) | about 35 min | 381 to 398 MB | 125 to 160 MB |
| 1080p, 60 fps, x420 10-bit | 10 | 7.2 frames/s (120 frames) | about 30 min | 325 MB | 125 MB |
| 2160p, 120 fps, x420 10-bit | 6 | 2.9 frames/s (120 frames) | about 2 h 25 min | 716 MB | 485 MB |

- After `releaseResources()`: 3 MB of GPU allocations.
- The test encode (HEVC Main10 through AVAssetWriter at 9 bits per pixel-second) gave 64.5 MB for 29.6 s at 1080p120, 131 MB per minute; `ffprobe` reads it as hevc Main 10, yuv420p10le, 120/1 fps, 3,547 frames. The bitrate is the Producer's to choose.
- Determinism (`Summit --video-check`): 7 frames from two renderers, forward and reverse order, identical SHA-256 in all four pixel formats.
- Flash rate in the rendered film's first 12 s (the show has a 25 per second shimmer in the build): 8.5 per second in normal mode (cap 10), 2.5 in photosensitive-safe mode (limit 3). Without the limiter the same passage measured 16.5.
- Camera port (`Summit --video-check-camera`): 171 reference rows, worst error 2e-17.
- `pe_video_direct` with `{"style":"hype","cut":30}` returns the same EDL as the Director's stored sample (compared as parsed JSON).

Not covered yet: Swift unit tests in the package (the checks above are harness commands), a release-build measurement, HDR (PQ/HLG) output, shadows cast by people and truss, mover gobos.
