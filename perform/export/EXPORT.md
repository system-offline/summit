# summit_export: rekordbox XML and CDJ/XDJ USB

Summit is the source of truth; rekordbox is an export target only. This crate writes:

- **rekordbox XML** (`xml.rs`): a file the user imports in rekordbox. It never touches rekordbox's own files.
- **USB sticks for Pioneer players** (`usb.rs`): the audio, ANLZ files, the Device Library (`export.pdb` and
  `exportExt.pdb`, CDJ-3000 and older), and OneLibrary (`exportLibrary.db`: XDJ-AZ, OPUS-QUAD, CDJ-3000X).

Neither format ever writes rekordbox's **Rating or Colour**: the pdb has `rating 0, color 0`, OneLibrary has
`rating NULL, color_id NULL`, and the XML has no `Rating` or `Colour` attribute. The read-back checks all three.

## App

The Sync header has a **CDJ / rekordbox** button that opens the sheet (`mac/Sources/Summit/Export/`). The sheet has:

- playlists to tick;
- a target: a mounted stick, a dropped or picked folder, or an XML file;
- **Preview changes**, a dry run that lists what is new, updated, removed, unchanged or skipped;
- **Export**, with progress, a Stop button, and the read-back result;
- a per-track **why** view: issues, grid source, key, cues, MP3 timing basis, and file path.

The JSON methods are `export.*`, routed by `perform_ffi::sc_call`. They are documented in `src/api.rs`. Each run is
recorded in `export_targets`, `export_runs` and `export_items`.

## USB layout and incremental export

```
Contents/<Album Artist|Artist>/<Album>/<file>     audio, copied from the read-only library (tmp + rename)
PIONEER/USBANLZ/Pxxx/xxxxxxxx/ANLZ0000.{DAT,EXT,2EX}   path hash = rbox_core::share::anlz_dir_usb
PIONEER/Artwork/000nn/a<n>.jpg, a<n>_m.jpg        80² and 240² thumbnails
PIONEER/rekordbox/export.pdb, exportExt.pdb, exportLibrary.db
PIONEER/SUMMIT/manifest.json                      what Summit wrote: uid → path, source identity, ANLZ digest
```

How a re-export decides what to write:

- **Audio** is copied only when the source file changed (content hash and size) or the copy is missing or the wrong
  size.
- **ANLZ files** are rewritten only when the track's digest changes. The digest covers metadata, grid, cues,
  timing, analysis versions and segments, plus `ANLZ_FORMAT`.
- **Tracks that leave the selection** are deleted, but only files listed in the manifest. Empty folders are pruned.
- **The two databases** are rebuilt each time. They are small.

A stick that has a rekordbox library Summit didn't write is refused unless the user ticks "Replace it". The audio on
it is never deleted, because only manifest-listed files are deleted. Targets inside `/`, `/System`, `$HOME` or
`~/Music` are refused. XML files are never written into `~/Library/Pioneer`, Application Support/Pioneer, or the
Music library.

## What goes in

| | XML | pdb | OneLibrary | ANLZ |
|---|---|---|---|---|
| Playlists and folders, in order | ✓ | ✓ | ✓ | |
| Title, artist, album, genre, label, year, comments, size, bitrate, sample rate | ✓ | ✓ | ✓ | |
| BPM, key (Camelot → rekordbox names) | ✓ | ✓ | ✓ | |
| Beat grid (static and dynamic) | TEMPO | | | PQTZ, PQT2 |
| Hot cues (A–H, colour, name), memory cues, loops | POSITION_MARK | | cue | PCOB, PCO2 |
| Waveforms: mono preview/detail, colour, 3-band | | | | PWAV, PWV2, PWV3, PWV4, PWV5, PWV6, PWV7, PWVC |
| Phrases (song structure) | | | | PSSI (masked, version 0) |
| Artwork | | ✓ | ✓ | |

**Grid choice:** the active grid is used, except when it is a legacy import with no first beat (BPM only, unknown
phase). In that case a user grid or an analyzed grid is used instead. Summit's own active grid is not changed.

## Timing (the grid offset)

Summit's positions are in Summit's decode time (`summit_codec`, Apple-exact gapless trims). Pioneer's timeline is
the **untrimmed** decode. Re-measured on 2026-12-18 against `~/Documents/rekordbox.xml` (180 files, 30 per class,
rekordbox − Summit after the offset below; perform/DESIGN.md › Codecs):

| class | Pioneer offset | residual (median) |
|---|---|---|
| AAC (m4a) | + priming (2112 frames, 47.9 ms) | −0.4 ms |
| ALAC, AIFF, WAV | 0 | +0.8 / −0.4 ms |
| MP3, no Xing/LAME header | + 529 (12.0 ms) | −1.3 ms |
| MP3 with iTunSMPB | + 529 + its delay (+1 frame if an Info frame) | −1.2 ms |
| MP3 with LAME header | + 529 + LAME delay (usually 1105, 25.06 ms), +1152 on the majority class | −1.1 ms (17/30 in the +1 class) |

Which class a tagged MP3 falls into (+0 or +1 frame) **cannot be predicted from its headers**. I checked the
encoder string, LAME CRC, flags, ID3 size, `main_data_begin`, date added and track id. Files from the same
Lavc58.35 encoder split 44/40 between classes. So:

- **offset = Summit's trim + extra_frames × 1152 samples (+ a user adjustment)** for MP3, the priming for AAC;
- `extra_frames` is **measured per file** when `~/Documents/rekordbox.xml` (a user export, read only) has a grid
  with the same BPM (analyzer MP3 bias 1.3 ms removed);
- otherwise `extra_frames` defaults to **+1 frame**, the majority class, and the why view shows
  `mp3_offset_assumed`.

The offset is added to every position written: grid, cues, and waveform time.

**Still assumed:** that CDJs and the XDJ-AZ use rekordbox's timeline. This is expected, since rekordbox analysed for
them, but it is not yet confirmed on hardware.

## Verification (`verify.rs`; runs after every export when `verify` is on)

Each format is read back with a reader that doesn't share the writer's code:

- **`export.pdb`**:
  - `rekordcrate` (MPL-2.0) parses every page and row;
  - `rekordbox-pdb` (MIT) checks each track's title, tempo, key, size, ANLZ path and rating/colour = 0, plus the
    playlist tree and its entry order.
- **ANLZ**: `rekordcrate` parses DAT, EXT and 2EX, and checks beat count, first beat time and bar position, hot and
  memory cue counts, PPTH path, and PWV3 length.
  - rekordcrate 0.3.0 reads a point cue's type as 0, but rekordbox writes 1 (Deep Symmetry and rbox agree on 1).
    The verifier maps 1 → 0 on its in-memory copy.
- **`exportLibrary.db`**: decrypted with our SQLCipher, then checked with SQLite: `integrity_check`,
  `foreign_key_check`, contents, playlists, cue count, and no rating/colour.
- **Audio**: every file is present at its path with the source size.
- **XML**: `rekordcrate::xml` (serde schema) and our reader check the tracks, TEMPO, marks, key and playlists, and
  that there is no Rating/Colour.

Independent cross-check, in a scratch project with full `rbox` (its own SQLCipher via openssl, diesel models,
device-library reader, ANLZ reader). It opens copies of the files:

- rbox opens our `exportLibrary.db` and reads contents, cues and playlists;
- rbox opens our `export.pdb` and reads contents and playlists with their entries;
- rbox parses all ANLZ files;
- our decryptor opens an `exportLibrary.db` that rbox created.

## OneLibrary without `libsqlite3-sys` conflicts

rbox-onelib links SQLCipher through `libsqlite3-sys =0.38`, while summit_core's rusqlite uses 0.36. Cargo allows
only one `links = "sqlite3"`. So `onelib.rs` builds a plain SQLite file with 80 reserved bytes per page, and
`sqlcipher.rs` encrypts it page by page in pure Rust using SQLCipher 4 defaults:

- PBKDF2-HMAC-SHA512, 256000 iterations;
- AES-256-CBC;
- HMAC-SHA512 over ciphertext ‖ IV ‖ page number;
- page 1 keeps its 16-byte salt.

The schema comes from rbox-onelib 0.3.2, with three fixes. rbox's own diesel models and pyrekordbox both disagree
with rbox's `schema.sql` on these points:

- `content.artist_id_originalArtist` (rbox's `schema.sql` has `originalartist_id`, which rbox's own reader rejects);
- `content.djPlayCount` (from pyrekordbox's model);
- foreign keys now point at the real primary keys (`artist(artist_id)` and so on). rbox's `artist(id)` is a
  "foreign key mismatch" error as soon as SQLite enforces FKs, and rbox's own `create_artist` fails on it.

## Licences

- `rbox-core`, `rbox-anlz`, `rbox-devlib` 0.3.2: **GPL-3.0**. The OneLibrary schema is also taken from rbox-onelib
  (GPL-3.0).
- `rekordcrate` 0.3.0: MPL-2.0, used only for verification.
- `rekordbox-pdb` 0.1.0: MIT, used only for verification.
- `image`, `quick-xml`, RustCrypto (`aes`, `cbc`, `hmac`, `sha2`, `pbkdf2`, `sha1`), `getrandom`,
  `unicode-normalization`: MIT/Apache-2.0.

Linking GPL-3.0 crates into `perform_ffi` (feature `core`) makes the Mac app binary GPL-3.0-bound when distributed.
The user said GPL is fine.

## Known gaps

- **Hardware check:** not run yet. The XDJ-AZ was disconnected, and nothing may be written to a real stick until
  the user OKs a dedicated one.
- **Not exported yet:**
  - My Tags (rekordbox tags aren't useful per the user);
  - hot-cue colour *index* (the RGB is written, the palette index is 0);
  - the PVBR seek index (zeros, as in rekordbox's own demo export);
  - smart playlists (only their stored items are exported).
- **Phrase mapping:** the PSSI phrase kinds and mood are a heuristic mapping from Summit's segment labels (mood
  High).
- **Artwork:** tested with a generated image (unit test). The scratch DB had no artwork rows, so it wasn't tested
  end to end on real files.
