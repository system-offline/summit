# Summit Lighting: show videos (team brief)

## The user's request (verbatim)
"generate a video for each song - this should involve sampling some different camera angles, panning around the scene from different vantage points, composing it into a video from different angles to put on a light show. This would be a video that I'd send to someone who's considering an event and lighting, and I want to show how good it could look. It's okay if this takes a while, but it should be very high framerate and in an efficient format. These videos should get stored in an inner menu of the lighting page, I'd need to be able to copy them to download folder etc, and also delete them when no longer needed. Get super creative with how this could look, like take my prompt and make it like a professional videographer's magnum opus"

## What we're making
A per-track, cinematic, sales-quality film of the light show. Offline rendering (quality over speed). The edit is cut to the music. The audio is the track itself.

## Team (shared worktree ~/summit-wt/video, branch agent/video; each member owns a folder)
- **Director:** shot grammar, camera language, edit decision list (EDL) from the music. Owns `perform/video/director/` and `DIRECTION.md`.
- **Cinematographer/Renderer:** offline Metal renderer at film quality, camera rigs, lens model. Owns `mac/Sources/Summit/Lighting/Video/Render/` (+ shader additions, coordinated).
- **Producer:** encode/mux pipeline, job queue, storage, Lighting › Videos library UI. Owns `mac/Sources/Summit/Lighting/Video/` except `Render/`, plus `perform/video/pipeline/`.

## Contracts (agree early; keep them in this folder)
- `EDL.md`: the Director's JSON format. A shot list with time ranges in track time, camera rig and path keyframes (position, target, FOV/focal length, aperture/focus distance, roll), movement curves, transition type (cut, whip, match-cut, dissolve, flash-to-white on drops), speed ramps, and per-shot "why" (the musical reason).
- `RENDER.md`: the renderer's API. Given (show, venue, track timeline, EDL, settings) it renders frames at time t, deterministically, offscreen. Frames come back as CVPixelBuffers (IOSurface-backed) for zero-copy encode.
- `PIPELINE.md`: settings (resolution 1080p/4K, frame rate, codec, quality), outputs, and storage layout.

## Product rules
- Mac only; the lighting subsystem costs nothing when off or when no job is running.
- **Frame rate:** "very high framerate" means 120 fps by default, with 60 as an option. The render is offline, so frames are never dropped; time is decoupled from wall clock.
- **Efficient format:** HEVC (H.265) via VideoToolbox in a .mp4/.mov with AAC audio, 10-bit where it helps (beams and haze gradients band badly in 8-bit). Optionally an HDR (HLG/PQ) master if it really looks better. Keep file sizes sensible for sending (report the MB per minute).
- **Library:** Lighting › Videos, an inner menu or tab of the Lighting screen.
  - Per row: thumbnail, title, duration, resolution, fps and size.
  - Actions: play inline, Reveal in Finder, "Copy to Downloads", drag out to Finder or Mail, Share…, and Delete (undo via the toast). Rename optional.
  - A progress bar with ETA and Cancel.
  - Generation is started from the track menu ("Make show video…") and from the Lighting screen, with a short options sheet (style/intensity, length: full track or a 30/60 s highlight, resolution, fps).
- **Storage:** ~/Documents/Summit Show Videos/ (or ~/summit/data/videos); pick one and document it.
- **Safety:** never send DMX to real fixtures. Rendering never needs hardware. Music files are read only.
- The UI follows the existing Summit style: no cards, hairlines, EN/JA via L(), intuitive drag & drop.
