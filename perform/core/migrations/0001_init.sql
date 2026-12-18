-- Summit core database, schema 1. Reasoning: perform/core/SCHEMA.md.
-- Conventions: INTEGER PRIMARY KEY ids for joins, `uid` TEXT for ids that leave the Mac (phone, URLs, exports);
-- times are unix milliseconds (INTEGER, *_at); positions inside a track are milliseconds (REAL, *_ms);
-- JSON lives in TEXT columns; vectors are little-endian f32 BLOBs; enums are CHECKed TEXT.

CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL                       -- JSON
) WITHOUT ROWID;

-- ======================================================================= library sources and file identity

CREATE TABLE watch_folders (
  id              INTEGER PRIMARY KEY,
  path            TEXT NOT NULL UNIQUE,     -- absolute; Summit only ever reads below it
  name            TEXT,
  enabled         INTEGER NOT NULL DEFAULT 1,
  added_at        INTEGER NOT NULL,
  last_scan_at    INTEGER,
  last_scan_stats TEXT,                     -- JSON ScanStats
  status          TEXT NOT NULL DEFAULT 'ok' CHECK (status IN ('ok','offline','error')),
  error           TEXT
);

CREATE TABLE files (
  id            INTEGER PRIMARY KEY,
  folder_id     INTEGER REFERENCES watch_folders(id) ON DELETE SET NULL,
  track_id      INTEGER REFERENCES tracks(id) ON DELETE SET NULL,
  path          TEXT NOT NULL UNIQUE,       -- as the file system spells it
  path_key      TEXT NOT NULL UNIQUE,       -- NFC + case-folded: the matching key (APFS ignores case, Music.app recases)
  size          INTEGER NOT NULL,
  mtime_ns      INTEGER NOT NULL,
  dev           INTEGER,
  inode         INTEGER,                    -- (dev, inode) survives renames and moves within a volume
  content_hash  TEXT,                       -- sha1 of the 256 KiB at mid-file, 20 hex (same as the legacy db)
  fingerprint   BLOB,                       -- acoustic fingerprint, optional (survives re-encodes and re-tags)
  format        TEXT,                       -- mp3 | m4a | aiff | wav | flac ...
  codec         TEXT,
  sample_rate   INTEGER,
  channels      INTEGER,
  bit_depth     INTEGER,
  bitrate       INTEGER,                    -- kbit/s
  duration_ms   INTEGER,
  file_tags     TEXT,                       -- JSON: tags as read at the last scan (the import baseline)
  status        TEXT NOT NULL DEFAULT 'ok' CHECK (status IN ('ok','missing','skipped','unreadable')),
  skip_reason   TEXT,                       -- too_short | too_long | unreadable | ...
  first_seen_at INTEGER NOT NULL,
  last_seen_at  INTEGER NOT NULL,
  missing_since INTEGER
);
CREATE INDEX files_track  ON files(track_id);
CREATE INDEX files_folder ON files(folder_id);
CREATE INDEX files_hash   ON files(content_hash, size);
CREATE INDEX files_inode  ON files(dev, inode);

-- Cover art is not copied out of the files (embedded art averages ~600 KB; copying it doubled the library's
-- art on disk): a row records the image's hash and one file that embeds it; bytes are read from that file on
-- demand (`artwork.get`). Thumbnails, if wanted, are the app's cache (`thumb_path`).
CREATE TABLE artwork (
  id         INTEGER PRIMARY KEY,
  hash       TEXT NOT NULL UNIQUE,          -- sha1 of the image bytes (dedupes album art)
  mime       TEXT,
  bytes      INTEGER,
  file_id    INTEGER REFERENCES files(id) ON DELETE SET NULL,   -- a file that embeds it
  thumb_path TEXT                           -- optional cache file under the data dir (never inside a watch folder)
);

-- ======================================================================= tracks (Summit owns the metadata)

CREATE TABLE tracks (
  id           INTEGER PRIMARY KEY,
  uid          TEXT NOT NULL UNIQUE,        -- stable public id (16 hex); legacy ids are kept
  file_id      INTEGER REFERENCES files(id) ON DELETE SET NULL,   -- the file that plays
  title        TEXT,
  artist       TEXT,
  album_artist TEXT,
  album        TEXT,
  remixer      TEXT,
  composer     TEXT,
  genre        TEXT,
  label        TEXT,
  year         INTEGER,
  track_no     INTEGER,
  disc_no      INTEGER,
  grouping     TEXT,
  comment      TEXT,
  artwork_id   INTEGER REFERENCES artwork(id) ON DELETE SET NULL,
  edited       TEXT NOT NULL DEFAULT '[]',  -- JSON array of fields the user changed: rescans never overwrite them
  duration_ms  INTEGER,
  -- Effective musical values, shown everywhere and exported. They mirror the active beatgrid / key row
  -- (see beatgrids, track_keys); *_source says where they came from.
  bpm          REAL,
  bpm_source   TEXT CHECK (bpm_source IN ('analyzed','user','imported')),
  key          TEXT,                        -- Camelot, e.g. 8A
  key_source   TEXT CHECK (key_source IN ('analyzed','user','imported')),
  grid_locked  INTEGER NOT NULL DEFAULT 0,  -- 1: re-analysis stores its grid but never activates it
  key_locked   INTEGER NOT NULL DEFAULT 0,  -- 1: re-analysis stores its key but never activates it
  lufs         REAL,                        -- integrated loudness (mirror of loudness.integrated_lufs)
  preview_ms   REAL,                        -- most representative moment (audition point)
  hidden       INTEGER NOT NULL DEFAULT 0,  -- removed from the library by the user (the file stays)
  added_at     INTEGER NOT NULL,
  updated_at   INTEGER NOT NULL
);
CREATE INDEX tracks_file   ON tracks(file_id);
CREATE INDEX tracks_added  ON tracks(added_at);
CREATE INDEX tracks_artist ON tracks(artist COLLATE NOCASE);

CREATE VIRTUAL TABLE tracks_fts USING fts5(
  title, artist, album, remixer, genre, label, comment,
  content='tracks', content_rowid='id', tokenize='unicode61 remove_diacritics 2', prefix='2 3'
);
CREATE TRIGGER tracks_fts_ai AFTER INSERT ON tracks BEGIN
  INSERT INTO tracks_fts(rowid, title, artist, album, remixer, genre, label, comment)
  VALUES (new.id, new.title, new.artist, new.album, new.remixer, new.genre, new.label, new.comment);
END;
CREATE TRIGGER tracks_fts_ad AFTER DELETE ON tracks BEGIN
  INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, remixer, genre, label, comment)
  VALUES ('delete', old.id, old.title, old.artist, old.album, old.remixer, old.genre, old.label, old.comment);
END;
CREATE TRIGGER tracks_fts_au AFTER UPDATE OF title, artist, album, remixer, genre, label, comment ON tracks BEGIN
  INSERT INTO tracks_fts(tracks_fts, rowid, title, artist, album, remixer, genre, label, comment)
  VALUES ('delete', old.id, old.title, old.artist, old.album, old.remixer, old.genre, old.label, old.comment);
  INSERT INTO tracks_fts(rowid, title, artist, album, remixer, genre, label, comment)
  VALUES (new.id, new.title, new.artist, new.album, new.remixer, new.genre, new.label, new.comment);
END;

-- ======================================================================= analysis

-- One row per (track, kind): the job queue and the "why" view in one place.
CREATE TABLE analysis_state (
  track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind        TEXT NOT NULL,                -- Analyzer::kind(): beatgrid | key | loudness | waveform | structure | ...
  version     INTEGER NOT NULL DEFAULT 0,   -- analyzer version of the stored result (0 = none yet)
  status      TEXT NOT NULL CHECK (status IN ('queued','running','done','failed')),
  priority    INTEGER NOT NULL DEFAULT 0,   -- higher first (a track loaded on a deck jumps the queue)
  input_hash  TEXT,                         -- files.content_hash that was analysed (changed file = stale)
  attempts    INTEGER NOT NULL DEFAULT 0,
  error       TEXT,
  queued_at   INTEGER,
  started_at  INTEGER,
  finished_at INTEGER,
  run_ms      INTEGER,
  PRIMARY KEY (track_id, kind)
) WITHOUT ROWID;
CREATE INDEX analysis_queue ON analysis_state(priority DESC, queued_at) WHERE status = 'queued';

-- Beatgrids. Up to one per (track, source): the analyzer's, the user's and an imported one live side by side,
-- so "reset to analyzed" is just activating the analyzed row. tracks.bpm mirrors the active row.
CREATE TABLE beatgrids (
  id               INTEGER PRIMARY KEY,
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source           TEXT NOT NULL CHECK (source IN ('analyzed','user','imported')),
  imported_from    TEXT,                    -- rekordbox | soundswitch | legacy (source = imported)
  analyzer_version INTEGER,
  is_active        INTEGER NOT NULL DEFAULT 0,
  bpm              REAL NOT NULL,           -- representative BPM (static grid: the BPM)
  first_beat_ms    REAL NOT NULL,           -- position of the first downbeat (beat 1 of a bar)
  beats_per_bar    INTEGER NOT NULL DEFAULT 4,
  markers          BLOB,                    -- tempo markers (dynamic grid), 16 bytes each, see SCHEMA.md; NULL = static
  confidence       REAL,
  created_at       INTEGER NOT NULL,
  updated_at       INTEGER NOT NULL,
  UNIQUE (track_id, source)
);
CREATE UNIQUE INDEX beatgrids_active ON beatgrids(track_id) WHERE is_active = 1;

-- Keys, same pattern as grids: one per (track, source); tracks.key mirrors the active one.
CREATE TABLE track_keys (
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source           TEXT NOT NULL CHECK (source IN ('analyzed','user','imported')),
  key              TEXT NOT NULL,           -- Camelot
  confidence       REAL,
  alternatives     TEXT,                    -- JSON [{key, score}]
  analyzer_version INTEGER,
  created_at       INTEGER NOT NULL,
  PRIMARY KEY (track_id, source)
) WITHOUT ROWID;

CREATE TABLE loudness (
  track_id         INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  integrated_lufs  REAL,
  true_peak_db     REAL,
  lra              REAL,
  analyzer_version INTEGER,
  measured_at      INTEGER NOT NULL
);

-- Waveforms at several resolutions (overview for lists, detail for decks, hires for the grid editor).
CREATE TABLE waveforms (
  id               INTEGER PRIMARY KEY,
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  resolution       TEXT NOT NULL CHECK (resolution IN ('overview','detail','hires')),
  format           TEXT NOT NULL,           -- e.g. rgb3band_u8: 3 bytes (low, mid, high) per bin
  bins_per_second  REAL NOT NULL,
  data             BLOB NOT NULL,
  analyzer_version INTEGER,
  UNIQUE (track_id, resolution)
);

-- Phrases and sections (intro/build/drop/break/outro ...). Downbeats come from the active beatgrid.
CREATE TABLE segments (
  id               INTEGER PRIMARY KEY,
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  level            TEXT NOT NULL CHECK (level IN ('phrase','section')),
  start_ms         REAL NOT NULL,
  end_ms           REAL NOT NULL,
  kind             TEXT,                    -- intro | verse | chorus | build | drop | break | bridge | outro | other
  label            TEXT,
  energy           REAL,
  confidence       REAL,
  source           TEXT NOT NULL DEFAULT 'analyzed' CHECK (source IN ('analyzed','user','imported')),
  analyzer_version INTEGER
);
CREATE INDEX segments_track ON segments(track_id, level, start_ms);

-- Anything else an analyzer wants to keep (onset envelopes, band energies for the auto-scripter ...).
CREATE TABLE analysis_blobs (
  track_id         INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind             TEXT NOT NULL,
  format           TEXT NOT NULL,           -- json | f32le | ...
  data             BLOB NOT NULL,
  analyzer_version INTEGER,
  updated_at       INTEGER NOT NULL,
  PRIMARY KEY (track_id, kind)
);

-- ======================================================================= cues and loops

CREATE TABLE cues (
  id         INTEGER PRIMARY KEY,
  track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL CHECK (kind IN ('load','memory','hot')),  -- load = the CUE point a deck parks on
  slot       INTEGER,                       -- hot cue 0..7 (A..H); NULL otherwise
  start_ms   REAL NOT NULL,
  end_ms     REAL,                          -- set = a loop (hot loop / memory loop)
  name       TEXT,
  color      TEXT,                          -- #rrggbb
  source     TEXT NOT NULL DEFAULT 'user' CHECK (source IN ('user','analyzed','imported')),
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  CHECK ((kind = 'hot') = (slot IS NOT NULL))
);
CREATE INDEX cues_track ON cues(track_id);
CREATE UNIQUE INDEX cues_hot_slot ON cues(track_id, slot) WHERE kind = 'hot';
CREATE UNIQUE INDEX cues_load ON cues(track_id) WHERE kind = 'load';

-- ======================================================================= playlists, likes, history

-- One tree: folders, playlists and smart playlists (rekordbox's shape, so export is a walk).
CREATE TABLE playlists (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  parent_id  INTEGER REFERENCES playlists(id) ON DELETE CASCADE,  -- a folder; NULL = root
  kind       TEXT NOT NULL CHECK (kind IN ('folder','playlist','smart')),
  name       TEXT NOT NULL,
  position   REAL NOT NULL DEFAULT 0,       -- order among siblings
  smart      TEXT,                          -- JSON rules (kind = smart)
  origin     TEXT,                          -- JSON: where it came from (legacy id, rekordbox path)
  export     INTEGER NOT NULL DEFAULT 1,    -- include in rekordbox / USB exports
  version    INTEGER NOT NULL DEFAULT 0,    -- optimistic concurrency (phone edits)
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE INDEX playlists_parent ON playlists(parent_id, position);

CREATE TABLE playlist_items (
  playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  position    INTEGER NOT NULL,
  track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  added_at    INTEGER,
  PRIMARY KEY (playlist_id, position)
) WITHOUT ROWID;
CREATE INDEX playlist_items_track ON playlist_items(track_id);

CREATE TABLE likes (
  track_id   INTEGER PRIMARY KEY REFERENCES tracks(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL
);

-- A DJ set (or practice session) played in Summit: its plays point here.
CREATE TABLE sets (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  kind       TEXT NOT NULL DEFAULT 'set' CHECK (kind IN ('set','practice','listening')),
  name       TEXT,
  venue_id   INTEGER REFERENCES venues(id) ON DELETE SET NULL,
  started_at INTEGER NOT NULL,
  ended_at   INTEGER,
  notes      TEXT
);

CREATE TABLE plays (
  id       INTEGER PRIMARY KEY,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  at       INTEGER NOT NULL,
  secs     REAL,                            -- how long it was heard
  client   TEXT,                            -- mac | phone | desktop | ...
  context  TEXT NOT NULL DEFAULT 'listen' CHECK (context IN ('listen','deck','preview')),
  set_id   INTEGER REFERENCES sets(id) ON DELETE SET NULL,
  deck     INTEGER
);
CREATE INDEX plays_at    ON plays(at);
CREATE INDEX plays_track ON plays(track_id);
CREATE INDEX plays_set   ON plays(set_id) WHERE set_id IS NOT NULL;

-- ======================================================================= tags (Genre / Beat / Sound / Components)

-- rekordbox My Tag has 4 columns; Summit's categories map onto them (Feel -> Beat; Mood, Texture, Era, Edit -> Sound;
-- Vocals, Lead -> Components).
CREATE TABLE tag_categories (
  id        INTEGER PRIMARY KEY,
  name      TEXT NOT NULL UNIQUE,
  rb_column TEXT NOT NULL CHECK (rb_column IN ('Genre','Beat','Sound','Components')),
  position  INTEGER NOT NULL DEFAULT 0,
  exclusive INTEGER NOT NULL DEFAULT 0      -- at most one tag of this category per track
);

CREATE TABLE tags (
  id          INTEGER PRIMARY KEY,
  category_id INTEGER NOT NULL REFERENCES tag_categories(id) ON DELETE CASCADE,
  name        TEXT NOT NULL,
  parent_id   INTEGER REFERENCES tags(id) ON DELETE SET NULL,   -- e.g. Deep House under House
  prompt      TEXT,                         -- text prompt for the CLAP worker
  color       TEXT,
  position    INTEGER NOT NULL DEFAULT 0,
  UNIQUE (category_id, name)
);

CREATE TABLE track_tags (
  track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  tag_id     INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  status     TEXT NOT NULL CHECK (status IN ('confirmed','rejected','suggested')),
  source     TEXT NOT NULL CHECK (source IN ('user','known','rule','model','imported')),
  weight     REAL,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (track_id, tag_id)
) WITHOUT ROWID;
CREATE INDEX track_tags_tag ON track_tags(tag_id, status);

-- ======================================================================= embeddings and the map (Python ML worker)

CREATE TABLE embeddings (
  track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind       TEXT NOT NULL,                 -- clap | effnet | rhythm | ...
  model      TEXT,
  dim        INTEGER NOT NULL,
  vec        BLOB NOT NULL,                 -- f32 LE
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (track_id, kind)
);

CREATE TABLE embedding_windows (
  track_id  INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  kind      TEXT NOT NULL,
  idx       INTEGER NOT NULL,
  offset_ms REAL NOT NULL,
  vec       BLOB NOT NULL,
  PRIMARY KEY (track_id, kind, idx)
);

CREATE TABLE map_spaces (
  space       TEXT PRIMARY KEY,             -- clap | effnet | combined | ...
  label       TEXT,
  kinds       TEXT NOT NULL,                -- JSON array of embedding kinds
  params      TEXT,                         -- JSON (UMAP settings ...)
  computed_at INTEGER
);

CREATE TABLE map_points (
  space    TEXT NOT NULL REFERENCES map_spaces(space) ON DELETE CASCADE,
  track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  x REAL NOT NULL, y REAL NOT NULL,         -- 2D map
  x3 REAL, y3 REAL, z3 REAL,                -- 3D galaxy
  cluster INTEGER,
  family  INTEGER,
  PRIMARY KEY (space, track_id)
) WITHOUT ROWID;

CREATE TABLE map_regions (
  space        TEXT NOT NULL REFERENCES map_spaces(space) ON DELETE CASCADE,
  level        TEXT NOT NULL CHECK (level IN ('cluster','family')),
  region       INTEGER NOT NULL,
  parent       INTEGER,                     -- a cluster's family
  label        TEXT,
  label_source TEXT NOT NULL DEFAULT 'auto' CHECK (label_source IN ('auto','user')),
  PRIMARY KEY (space, level, region)
) WITHOUT ROWID;

-- "Which of these three is the odd one out?" answers, for tuning similarity.
CREATE TABLE similarity_judgments (
  id  INTEGER PRIMARY KEY,
  a   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  b   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  odd INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  at  INTEGER NOT NULL
);

-- Cached lookups (Discogs, Last.fm, MusicBrainz, a rekordbox collection export) and derived features.
CREATE TABLE external_meta (
  track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  source     TEXT NOT NULL,
  data       TEXT NOT NULL,                 -- JSON
  fetched_at INTEGER NOT NULL,
  PRIMARY KEY (track_id, source)
) WITHOUT ROWID;

-- ======================================================================= lighting

CREATE TABLE fixture_profiles (
  id           INTEGER PRIMARY KEY,
  uid          TEXT NOT NULL UNIQUE,
  manufacturer TEXT NOT NULL,
  model        TEXT NOT NULL,
  mode         TEXT NOT NULL DEFAULT '',    -- DMX personality, e.g. "8ch"
  kind         TEXT NOT NULL CHECK (kind IN ('par','wash','bar','pixel_bar','moving_head','scanner','strobe','fog','haze','laser','effect','dimmer','other')),
  channels     TEXT NOT NULL,               -- JSON [{offset, kind, default, ...}] (perform_lighting::venue::Channel)
  physical     TEXT,                        -- JSON: beam angle, pan/tilt range, pixel count, size (3D stage)
  source       TEXT NOT NULL DEFAULT 'user' CHECK (source IN ('builtin','soundswitch','user')),
  UNIQUE (manufacturer, model, mode)
);

CREATE TABLE venues (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  name       TEXT NOT NULL,
  source     TEXT NOT NULL DEFAULT 'user' CHECK (source IN ('user','soundswitch')),
  is_default INTEGER NOT NULL DEFAULT 0,
  stage      TEXT,                          -- JSON: room / stage / truss geometry for the 3D view
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE UNIQUE INDEX venues_default ON venues(is_default) WHERE is_default = 1;

CREATE TABLE fixtures (
  id         INTEGER PRIMARY KEY,
  venue_id   INTEGER NOT NULL REFERENCES venues(id) ON DELETE CASCADE,
  profile_id INTEGER NOT NULL REFERENCES fixture_profiles(id),
  name       TEXT NOT NULL,
  universe   INTEGER NOT NULL DEFAULT 0,
  address    INTEGER NOT NULL CHECK (address BETWEEN 1 AND 512),
  position   INTEGER NOT NULL DEFAULT 0,    -- stage order (left to right)
  pos_x REAL, pos_y REAL, pos_z REAL,       -- metres, stage space (3D view)
  rot_x REAL, rot_y REAL, rot_z REAL,       -- degrees
  invert_pan INTEGER NOT NULL DEFAULT 0,
  invert_tilt INTEGER NOT NULL DEFAULT 0,
  extra      TEXT                           -- JSON
);
CREATE INDEX fixtures_venue ON fixtures(venue_id, position);

CREATE TABLE fixture_groups (
  id       INTEGER PRIMARY KEY,
  venue_id INTEGER NOT NULL REFERENCES venues(id) ON DELETE CASCADE,
  name     TEXT NOT NULL,                   -- all | wedges | bars | ... (show tracks address groups by name)
  position INTEGER NOT NULL DEFAULT 0,
  UNIQUE (venue_id, name)
);

CREATE TABLE fixture_group_members (
  group_id   INTEGER NOT NULL REFERENCES fixture_groups(id) ON DELETE CASCADE,
  fixture_id INTEGER NOT NULL REFERENCES fixtures(id) ON DELETE CASCADE,
  position   INTEGER NOT NULL DEFAULT 0,    -- order within the group (chases run in this order)
  PRIMARY KEY (group_id, fixture_id)
) WITHOUT ROWID;

CREATE TABLE dmx_outputs (
  id       INTEGER PRIMARY KEY,
  venue_id INTEGER NOT NULL REFERENCES venues(id) ON DELETE CASCADE,
  universe INTEGER NOT NULL DEFAULT 0,
  kind     TEXT NOT NULL CHECK (kind IN ('artnet','sacn','enttec','control_one')),
  target   TEXT,                            -- IP / serial port / USB serial number
  enabled  INTEGER NOT NULL DEFAULT 0,      -- real output only when the user turns it on
  settings TEXT
);

-- Generator presets (style + parameters), built-in and the user's own.
CREATE TABLE show_styles (
  id       INTEGER PRIMARY KEY,
  name     TEXT NOT NULL UNIQUE,
  params   TEXT NOT NULL,                   -- JSON: energy, palette, strobe, movement, chase speed ...
  builtin  INTEGER NOT NULL DEFAULT 0,
  position INTEGER NOT NULL DEFAULT 0
);

-- Light shows per track, versioned: every generate / edit / import adds a row; one is active per track.
CREATE TABLE shows (
  id                INTEGER PRIMARY KEY,
  uid               TEXT NOT NULL UNIQUE,
  track_id          INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  venue_id          INTEGER REFERENCES venues(id) ON DELETE SET NULL,
  version           INTEGER NOT NULL,       -- 1, 2, 3 ... per track
  parent_id         INTEGER REFERENCES shows(id) ON DELETE SET NULL,   -- the version it was edited from
  source            TEXT NOT NULL CHECK (source IN ('generated','edited','imported')),
  name              TEXT,
  style             TEXT,
  params            TEXT,                   -- JSON generator parameters
  generator         TEXT,
  generator_version TEXT,
  seed              INTEGER,
  schema_version    INTEGER NOT NULL DEFAULT 1,   -- perform_lighting::show::SHOW_VERSION
  grid_id           INTEGER REFERENCES beatgrids(id) ON DELETE SET NULL, -- the grid it was timed against
  data              TEXT NOT NULL,          -- JSON Show (perform/LIGHTING.md "Show schema")
  is_active         INTEGER NOT NULL DEFAULT 0,
  created_at        INTEGER NOT NULL,
  updated_at        INTEGER NOT NULL,
  UNIQUE (track_id, version)
);
CREATE UNIQUE INDEX shows_active ON shows(track_id) WHERE is_active = 1;

CREATE TABLE scenes (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  venue_id   INTEGER REFERENCES venues(id) ON DELETE CASCADE,   -- NULL = any venue (group names only)
  name       TEXT NOT NULL,
  color      TEXT,
  position   INTEGER NOT NULL DEFAULT 0,
  data       TEXT NOT NULL,                 -- JSON look: per group colour / intensity / effect
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE cue_stacks (
  id         INTEGER PRIMARY KEY,
  uid        TEXT NOT NULL UNIQUE,
  venue_id   INTEGER REFERENCES venues(id) ON DELETE CASCADE,
  name       TEXT NOT NULL,
  mode       TEXT NOT NULL DEFAULT 'manual' CHECK (mode IN ('manual','loop','beat')),
  position   INTEGER NOT NULL DEFAULT 0,
  settings   TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE cue_stack_steps (
  id            INTEGER PRIMARY KEY,
  stack_id      INTEGER NOT NULL REFERENCES cue_stacks(id) ON DELETE CASCADE,
  position      INTEGER NOT NULL,
  scene_id      INTEGER REFERENCES scenes(id) ON DELETE SET NULL,
  name          TEXT,
  fade_ms       REAL NOT NULL DEFAULT 0,
  trigger       TEXT NOT NULL DEFAULT 'go' CHECK (trigger IN ('go','after_ms','after_beats','next_phrase')),
  trigger_value REAL,
  UNIQUE (stack_id, position)
);

-- ======================================================================= controllers

CREATE TABLE controllers (
  id           INTEGER PRIMARY KEY,
  kind         TEXT NOT NULL CHECK (kind IN ('djcontrol_mix','control_one','xdj_az','prodj_link','midi','hid')),
  name         TEXT NOT NULL,
  match        TEXT,                        -- JSON: MIDI port name / USB vid:pid / serial / Pro DJ Link player no.
  enabled      INTEGER NOT NULL DEFAULT 1,
  mapping_id   INTEGER REFERENCES controller_mappings(id) ON DELETE SET NULL,
  settings     TEXT,
  last_seen_at INTEGER
);

CREATE TABLE controller_mappings (
  id              INTEGER PRIMARY KEY,
  uid             TEXT NOT NULL UNIQUE,
  controller_kind TEXT NOT NULL,
  name            TEXT NOT NULL,
  builtin         INTEGER NOT NULL DEFAULT 0,
  created_at      INTEGER NOT NULL,
  updated_at      INTEGER NOT NULL
);

CREATE TABLE mapping_bindings (
  id         INTEGER PRIMARY KEY,
  mapping_id INTEGER NOT NULL REFERENCES controller_mappings(id) ON DELETE CASCADE,
  input      TEXT NOT NULL,                 -- midi:1:cc:33 | midi:1:note:11 | hid:... | prodj:...
  action     TEXT NOT NULL,                 -- deck.play | mixer.xfader | light.strobe | light.scene ...
  params     TEXT,                          -- JSON (deck, scene id, curve ...)
  mode       TEXT NOT NULL DEFAULT 'momentary' CHECK (mode IN ('momentary','toggle','absolute','relative')),
  position   INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX mapping_bindings_mapping ON mapping_bindings(mapping_id);

-- ======================================================================= phone / devices and sync

CREATE TABLE devices (
  id           INTEGER PRIMARY KEY,
  uid          TEXT NOT NULL UNIQUE,
  name         TEXT NOT NULL,
  kind         TEXT NOT NULL CHECK (kind IN ('phone','dap','usb','other')),
  sync_cursor  INTEGER NOT NULL DEFAULT 0,  -- changes.seq the device has acknowledged
  settings     TEXT,                        -- JSON: what to keep on it (playlists, likes, size cap ...)
  last_seen_at INTEGER,
  last_sync_at INTEGER
);

CREATE TABLE device_tracks (
  device_id    INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  track_id     INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  state        TEXT NOT NULL CHECK (state IN ('wanted','present','removing')),
  content_hash TEXT,
  bytes        INTEGER,
  synced_at    INTEGER,
  PRIMARY KEY (device_id, track_id)
) WITHOUT ROWID;

CREATE TABLE device_playlists (
  device_id   INTEGER NOT NULL REFERENCES devices(id) ON DELETE CASCADE,
  playlist_id INTEGER NOT NULL REFERENCES playlists(id) ON DELETE CASCADE,
  PRIMARY KEY (device_id, playlist_id)
) WITHOUT ROWID;

-- Change log for incremental sync: devices pull everything after their cursor. Filled by triggers.
CREATE TABLE changes (
  seq       INTEGER PRIMARY KEY AUTOINCREMENT,
  entity    TEXT NOT NULL,                  -- track | playlist | like
  entity_id INTEGER NOT NULL,
  op        TEXT NOT NULL CHECK (op IN ('upsert','delete')),
  at        INTEGER NOT NULL
);
CREATE INDEX changes_entity ON changes(entity, entity_id);

CREATE TRIGGER changes_track_ins AFTER INSERT ON tracks BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('track', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_track_upd AFTER UPDATE ON tracks BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('track', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_track_del AFTER DELETE ON tracks BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('track', old.id, 'delete', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_playlist_ins AFTER INSERT ON playlists BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('playlist', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_playlist_upd AFTER UPDATE ON playlists BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('playlist', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_playlist_del AFTER DELETE ON playlists BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('playlist', old.id, 'delete', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_like_ins AFTER INSERT ON likes BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('like', new.track_id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_like_del AFTER DELETE ON likes BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('like', old.track_id, 'delete', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;

-- ======================================================================= export (rekordbox XML / CDJ USB)

CREATE TABLE export_targets (
  id             INTEGER PRIMARY KEY,
  kind           TEXT NOT NULL CHECK (kind IN ('rekordbox_xml','device_usb')),
  name           TEXT NOT NULL,
  location       TEXT,                      -- XML path / mount point
  volume_uuid    TEXT,                      -- USB stick identity
  settings       TEXT,                      -- JSON: which playlists, include cues/grids ...
  last_export_at INTEGER
);

CREATE TABLE export_items (
  target_id   INTEGER NOT NULL REFERENCES export_targets(id) ON DELETE CASCADE,
  track_id    INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  remote_id   TEXT,                         -- id on the target (rekordbox TrackID, PDB row id)
  remote_path TEXT,
  exported_hash TEXT,                       -- hash of what was written (metadata + cues + grid): re-export when changed
  exported_at INTEGER NOT NULL,
  PRIMARY KEY (target_id, track_id)
) WITHOUT ROWID;

CREATE TABLE export_runs (
  id          INTEGER PRIMARY KEY,
  target_id   INTEGER NOT NULL REFERENCES export_targets(id) ON DELETE CASCADE,
  started_at  INTEGER NOT NULL,
  finished_at INTEGER,
  status      TEXT NOT NULL CHECK (status IN ('running','done','failed')),
  stats       TEXT,
  error       TEXT
);
