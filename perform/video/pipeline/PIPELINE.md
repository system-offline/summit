# PIPELINE.md: show videos, from the sheet to the file (Producer)

Code: `mac/Sources/Summit/Lighting/Video/SVP*.swift` (types prefixed `SVP`; the renderer is `Render/`, RENDER.md).
Tests: `mac/Tests/ShowVideoTests`. Harness: `Summit --video-make`, `Summit --video-probe`.

## 1. What the user gets

A film of one track's light show for someone who's considering an event: the song plays through in real time, the
lights are in sync, cameras move around the stage and cut to the music. No people. Made offline, as long as it takes,
then kept in Lighting › Videos to play, copy to Downloads, share, drag out, or delete.

## 2. Settings (the sheet)

| setting | choices | default | what it changes |
|---|---|---|---|
| Style | Showcase · Minimal | Showcase | the Director's style id (`pe_video_direct`, revision 3: both film the rig from the front; Minimal is mostly locked off) |
| Length | Full track · 60 s highlight · 30 s highlight | Full track | the Director's `cut` |
| Quality | 1080p60 · 1080p120 · 4K60 | 1080p60 | renderer size and fps, encoder bit rate |
| Titles | on / off | off | title card, lower thirds, end card (`overlays`) |

The sheet shows the estimated time (frames ÷ this Mac's measured render speed at that quality, before the first job the
speeds in RENDER.md section 7) and size (bit rate × length).

## 3. Output

| | 1080p120 | 1080p60 | 4K60 |
|---|---|---|---|
| video | HEVC Main 10, 4:2:0 10-bit (x420 straight from the renderer), BT.709 | same | same |
| average bit rate (ceiling) | 45 Mbit/s | 30 Mbit/s | 80 Mbit/s |
| size at the ceiling | 340 MB/min | 227 MB/min | 602 MB/min |
| keyframes | every second | every second | every second |
| audio | AAC-LC 48 kHz stereo 256 kbit/s | same | same |
| container | .mp4 (`hvc1`, moov first) | same | same |

The bit rate is an average target that VideoToolbox treats as a ceiling: dark stage frames need far less, and it spends
less. Measured: the 10 s 1080p60 test came out at 3.5 Mbit/s (28 MB/min) with clean haze gradients (section 6).

Encoding is VideoToolbox's HEVC encoder through `AVAssetWriter` (not real-time, frame reordering on).

### Storage

    ~/Documents/Summit Show Videos/                      (SUMMIT_VIDEOS_DIR overrides it, for tests and snapshots)
        Artist – Title · Showcase · 1080p120.mp4         the film
        Artist – Title · Showcase · 1080p120.json        its sidecar
        .posters/<id>.jpg                                the list's thumbnail (640 px, from the film half a second into the first drop, else at 40 %)
        .queue/<job id>/job.json                         an unfinished job (SVPJobRecord), rewritten at every checkpoint
        .queue/<job id>/edl.json                         the Director's EDL for it
        .queue/<job id>/chunk-0007.mov                   finished 4 s chunks (written as .part.mov, renamed when complete)

Names use the library's artist and title (not the file name), are made safe for Finder, and get " (2)" if taken.

### Sidecar (`SVPSidecar`, format `summit-show-video`, version 1)

`id`, `file`, `track {id, title, artist, show}`, `style`, `length`, `titles`, `settings {quality, width, height, fps,
codec, profile, pixelFormat, videoBitrate, audio, audioBitrate, container}`, `durationSeconds`, `bytes`, `created`
(ISO 8601), `renderSeconds`, `edl` (the Director's EDL verbatim). The Videos list is built from the sidecars whose film
is present.

## 4. The job

```
queued ─start─▶ directing ─directed─▶ rendering ─rendered─▶ finishing ─finished─▶ done
   │  (resumed job: start ─▶ rendering)      │                    │
   └─pause─▶ paused ─resume─▶ queued         ├─interrupt─▶ queued (quit, crash, Live mode, a deck plays)
            failed ─resume (retry)─▶ queued  ├─fail─▶ failed
   any non-final ─cancel─▶ cancelled (folder deleted)
```

`SVPJobState.next(_:)` is the whole machine; anything else is refused.

1. **Direct.** `pe_video_direct(show, style, cut, overlays)`; the EDL goes to `edl.json`. The overlays are rewritten
   with the library's title and artist and the job's language (EN/JA, captured when it was queued).
2. **Render.** One `SVRRenderer` per run, 1080p or 2160p, `x420` 10-bit. Frames go in chunks of 4 s of film (240
   frames at 60 fps). Per frame: render, draw the overlays into the planes (`SVPOverlayDrawer`: Core Text once per
   overlay, then BT.709 video-range blend with the fade), append to the chunk's writer. A finished chunk is renamed
   and recorded: that is the checkpoint.
3. **Finish.** The chunks are muxed in passthrough, each re-timed to its place (PTS and DTS shifted by the chunk's
   first frame), with the audio: an `AVMutableComposition` of the track's file laid out by `program.audio`
   (`out_start_ms`, `src_start_ms … src_end_ms`), gain ramps for `fade_in_ms` / `fade_out_ms`, read through an
   `AVAssetReaderAudioMixOutput` as 48 kHz float and encoded to AAC 256k. Then the poster and the sidecar.

### Rules

- **One at a time**, on its own thread at `.utility` QoS (below the UI, the audio and the live lights).
- **Held back** while Live mode is on or any Perform deck is playing: the running job stops at the next frame, drops
  its unfinished chunk and releases the GPU; it continues from its checkpoint when both are clear (checked once a
  second, and only while there is work).
- **Resumable** after a quit or crash: at launch (and when Lighting opens) unfinished jobs are read back; a job that
  was running comes back queued; only chunk files actually on disk count as done. A pause or crash loses at most one
  chunk (4 s of film).
- **Zero cost when idle:** no timer, no thread, no Metal when the queue is empty.
- Never sends DMX, never touches the engine's decks. The show file and the music file are only read.

## 5. UI (Lighting › Videos)

- **Stage | Videos** switch in Lighting's control bar (`light.view`, remembered).
- **Make show video…** in the track right-click menu (needs a light show; says so otherwise), as the film icon in
  the Light shows panel header, and in the Videos header for the selected track.
- The list: jobs first (thumbnail placeholder, title, settings, a 3 px progress bar, "Rendering 37 % · 22 min left ·
  11.8 frames/s", or why it's waiting, Pause/Resume, Cancel), then films (poster with duration, title, artist,
  style · length · quality, size, date). Click, ⌘-click, ⇧-click select; double-click or Space plays it inline
  (AVKit) with its "How it was made" line; Delete key deletes the selection.
- Actions (right-click and the player bar): Play, Copy to Downloads (never overwrites: "x 2.mp4"), Show in Finder,
  Share…, Delete (to the Trash, with Undo in the toast and ⌘Z). Drag a row to Finder, Mail or Messages.
- Header: count and total size, Delete all… (confirm, then the same undoable Trash move), open the folder.
- Empty state: "Right-click any track › Make Show Video…".

## 6. Measured (M4 Pro, debug build, other teams' builds running)

10 s of "Fine Day Anthem" at 1080p60, Showcase, titles on, through `--video-make`, interrupted after the first chunk
and resumed:

- render 4.9 to 7.7 frames/s (machine shared), mux + poster 0.7 s;
- `--video-probe` / ffprobe: 10.000 s, 600 frames, 60.000 fps, `hvc1` Main 10, yuv420p10le, BT.709; AAC LC 48 kHz
  stereo 250 kbit/s, audio 10.000 s;
- sync against the source file by cross-correlation at 2, 5 and 8 s: +0.00, −0.02, +0.00 ms (correlation 0.98–0.99);
- 4.7 MB (28 MB per minute).

Tests (`ShowVideoTests`, 10 tests, all passing): the state machine (every transition, refused events), the
checkpoint (only finished chunk files count; a crashed job comes back queued), the sidecar round trip (EDL inside),
overlay fades, the bit-rate choice, an interrupt in the middle of a chunk followed by a resume (270 frames, 4.500 s),
and a real 10 s 1080p60 30 s-highlight film: 600 frames, 60.000 fps, `hvc1` Main 10, 10-bit luma and chroma, AAC
stereo 48 kHz, audio length = video length, sync −0.02…+0.02 ms against the source at the mapped track time
(correlation 0.987–0.9997), the cut in range 0.0004 ms off the beat grid; 29.9 MB (24 Mbit/s: a drop is busy).

App path (snapshot process, invisible window, the queue's own methods): Make → queue → direct → render → mux →
Videos list; Copy to Downloads (file copied, byte-identical), Delete (film and sidecar in the Trash, list updated),
Undo (both back, list restored).

## 7. Checking

```
heavy swift test --build-path .build-<you> --filter ShowVideoTests     # state machine, resume, sidecar, a real 10 s 1080p60 film
Summit --video-make <show.json> <dir> --audio <file> --quality p1080_60 --seconds 10 [--stop-after 1]   # run twice to resume
Summit --video-probe <film.mp4> --source <audio file> --fps 60          # duration, fps, codec, bit depth, audio, sync, cuts vs beats
```
