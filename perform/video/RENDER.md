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

The room (`VizScene` plus the film's rear wall): floor y = 0, ceiling y = 4.8, walls x = ±9, back wall z = −3.2, rear wall z = 16. DJ booth at z ≈ −1.05, truss span at y = 4.0, z = 0.9, towers at x = ±6.2. Fixtures sit where the venue file puts them. The room is empty: no audience and no DJ are drawn; the film is about the rig.

`Summit --video-info <show.json>` prints bounds, fixtures (position, aim), anchors and sections as JSON.

The camera is a real one: position, look-at, focal length in mm on a 36 mm wide sensor, f-number, focus distance in metres, roll in degrees (positive = horizon clockwise). Depth of field follows the thin-lens formula from those values (circle of confusion capped at 2 % of the frame width), with a 7-blade aperture shape.

## 4. EDL v1 as implemented

The decoder (`SVREDL.decode`) reads `EDL.md` version 1 and nothing else. Evaluation is a port of the Director's reference:

- `timing` → `u`: monotone cubic (Fritsch–Carlson) with `rest` keys; `keys` → camera: linear or uniform Catmull-Rom. Checked against `director/testdata/camera_vectors.json`: `Summit --video-check-camera` (171 rows, worst error 2e-17).
- **One clock for the lights.** The frame index is program time; the camera, transitions, haze drift and grain run on it. The lights are always sampled in real time: `src_start_ms + (t − out_start_ms)`, one second of film per second of the song. `show_time` keys are ignored if present. Each sub-frame of the shutter samples its own instant of the show.
- Transitions: `cut`, `dissolve` (both shots rendered and blended in linear light), `dip_black`, `fade_in`, `fade_out`. Any other kind is treated as a cut.
- `look`: `exposure` in stops, `haze` as a multiplier of the settings, `wet_floor` 0…1 absolute. A shot's `look` replaces the film's. `crowd` is ignored.
- Not drawn by the renderer: `overlays` (the Producer's), `rig.foreground`, `rig.fixture`.

Notes for the Director, from looking at frames:
- `beam_ride` from 35 cm outside a wash cone's edge shows the cone end-on as one soft oval with the truss across it; MAIN's wedges are too wide for this shot to read as a beam. Looking along the row of cones would.
- `low_beam` (18 mm f/2.8, focus 4.6 m) is already at its hyperfocal distance: the softness of the cones there is the cone's own edge seen large, not depth of field (the frame is the same with depth of field off).
- `look.exposure` is applied per shot (blended across a dissolve). At +1 stop the room stays black; +2 turns the haze milky. A cap of about +1.2 is safe.
- Within about 6 m of an emitter the renderer stops the emitter itself down (to 3.5 % at half a metre) so macro shots show the LED lattice instead of a clipped white face; the beam in the haze is not dimmed.

## 5. Picture

Per sub-frame: planar floor reflection (scene and haze from the mirrored camera, half resolution, blurred by wetness) → geometry at 4× MSAA in HDR → beams in haze at half resolution (12 jittered steps per light, three-octave drifting noise, forward-scattering phase, clipped to the room) → depth-aware upsample, aerial haze, circle of confusion → depth of field (56-tap gather in the aperture's shape, spiral turned per sub-frame) → lens flares (glow, diffraction spikes, anamorphic streak, ghosts; occluded by depth) → accumulation. Per frame: 7-level bloom and veiling glare, exposure, AgX (or ACES) tonemap, vignette, grain, dither, sRGB encode, then BGRA8 / 10-bit RGB directly into the pixel buffer or a BT.709 video-range conversion into the two planes of `x420` / `x422`.

- Motion blur: `temporalSamples` sub-frames across a 180° shutter (6 at 120 fps, 10 at 60 fps), each with its own camera, lights and sub-pixel jitter, so it is also the anti-aliasing and makes haze and bokeh converge.
- Temporal stability: the sampling patterns that shape the image (pixel jitter, bokeh spiral) repeat every frame; only haze integration jitter, grain and dither change per frame, seeded by the frame index.
- Pixel bars: per-cell colours come from the sampler (`PELightCellF`) and light the bar's own segments; the bar's wash light takes the average of its cells.
- The room is a black box (drape walls, dark ceiling, polished black floor with a planar reflection); haze thins out under the ceiling. Emitting faces carry a hexagonal LED lattice (12.5 mm pitch on bars, 21 mm on wash lights) that resolves on close shots and filters to its mean at a distance.

## 6. Strobe safety

`SVRStrobeGuard` scans the track range the film uses at 240 Hz before rendering (well under a second), per fixture and for the rig as a whole.

- Normal: where flashing is faster than `strobeCapHz` (default 10), the fixture keeps its envelope and is gated at the cap rate, in unison, on program time.
- Photosensitive-safe: the cap is 2.5 per second and the gate is a raised cosine of half depth.

- `Summit --video-check` measures flashes per second (WCAG 2.3.1 general flash) in rendered frames for both modes.

## 7. Measured (M4 Pro, 24 GB, 2026-12-18, debug build, other teams' jobs running)

Release against debug, back to back, 240 frames 1080p120 on a heavily loaded machine (load average 25, other GPU work running): 3.4 against 3.2 frames/s. The renderer is GPU-bound; the build configuration hardly matters.

Latest run (empty room, EDL revision 2, Fine Day Anthem showcase, programme 62–82 s, 1080p120 x420 10-bit, 6 sub-frames, debug build on a loaded machine): 2,400 frames at 6.8 frames/s, process peak 429 MB, GPU 125 MB, 40.2 MB file. The figures below are from the first film (crowd still drawn, quieter machine).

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

Not covered yet: Swift unit tests in the package (the checks above are harness commands), a release-build measurement, HDR (PQ/HLG) output, shadows cast by truss and fixtures, mover gobos.
