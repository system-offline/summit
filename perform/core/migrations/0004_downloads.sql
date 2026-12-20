-- [downloads] The Downloads page: remote sources (SoundCloud likes / playlists, Bandcamp collection / wishlist /
-- cart, Beatport), what was in them at the last check, the DJ's decisions, and the sync pipeline's state
-- (staging -> hand-off to Apple Music -> imported). Reasoning: perform/core/SCHEMA.md "Downloads".
-- Nothing here is synced to the phone (no `changes` triggers).

-- A source the DJ picked to follow.
CREATE TABLE dl_sources (
  id              INTEGER PRIMARY KEY,
  service         TEXT NOT NULL,              -- soundcloud | bandcamp | beatport
  kind            TEXT NOT NULL,              -- likes | playlist | collection | wishlist | cart | library
  ext_id          TEXT NOT NULL DEFAULT '',   -- the service's id for a playlist ('' for likes, collection ...)
  name            TEXT NOT NULL,
  url             TEXT,
  enabled         INTEGER NOT NULL DEFAULT 1,
  playlist_name   TEXT,                       -- the Summit playlist new tracks go to (default "SC · <name>"); '' = none
  remote_count    INTEGER,
  last_checked_at INTEGER,
  last_error      TEXT,
  added_at        INTEGER NOT NULL,
  UNIQUE (service, kind, ext_id)
);

-- A track as a service lists it (one row per service track, however many sources contain it).
CREATE TABLE dl_items (
  id            INTEGER PRIMARY KEY,
  service       TEXT NOT NULL,
  ext_id        TEXT NOT NULL,
  title         TEXT NOT NULL DEFAULT '',
  artist        TEXT NOT NULL DEFAULT '',
  album         TEXT,
  label         TEXT,
  duration_ms   INTEGER,
  isrc          TEXT,
  url           TEXT,
  art_url       TEXT,
  -- ready: purchased / direct download. needs_you: a gated free download (the DJ clicks through in the browser).
  -- unavailable: nothing to download (stream only). to_buy: in a cart / wishlist, not bought yet.
  availability  TEXT NOT NULL DEFAULT 'unavailable' CHECK (availability IN ('ready','needs_you','unavailable','to_buy')),
  format        TEXT,                         -- what a download would be: alac | flac | wav | aiff | mp3 ...
  remote        TEXT,                         -- JSON, opaque to the core: the service layer's handle for this item
  ignored       INTEGER NOT NULL DEFAULT 0,   -- hidden on request (reversible)
  carted        TEXT,                         -- JSON {service, title, artist, url, at}: a match was added to a cart
  -- the sync pipeline (NULL = not started)
  stage         TEXT CHECK (stage IN ('queued','downloading','staged','handed','imported','failed')),
  stage_error   TEXT,
  staged_path   TEXT,                         -- the NEW file in Summit's staging folder (the only file Summit edits)
  staged_hash   TEXT,                         -- files.content_hash of it at hand-off: how the import is recognised
  staged_size   INTEGER,
  edit          TEXT,                         -- JSON {title, artist, mix, album, playlists:[name], art_path}: the cleanup
  handed_at     INTEGER,
  handed_path   TEXT,                         -- where it was put for Apple Music (the Auto-Add folder)
  imported_at   INTEGER,
  track_id      INTEGER REFERENCES tracks(id) ON DELETE SET NULL,   -- the library track it became
  batch         INTEGER,                      -- hand-off batch (the "12 added · analysing 4/12" line)
  first_seen_at INTEGER NOT NULL,
  last_seen_at  INTEGER NOT NULL,
  UNIQUE (service, ext_id)
);
CREATE INDEX dl_items_stage ON dl_items(stage) WHERE stage IS NOT NULL;
CREATE INDEX dl_items_track ON dl_items(track_id);

CREATE TABLE dl_item_sources (
  source_id INTEGER NOT NULL REFERENCES dl_sources(id) ON DELETE CASCADE,
  item_id   INTEGER NOT NULL REFERENCES dl_items(id) ON DELETE CASCADE,
  position  INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (source_id, item_id)
) WITHOUT ROWID;
CREATE INDEX dl_item_sources_item ON dl_item_sources(item_id);

-- The DJ's corrections to matching, remembered: "that's the same track" / "that's a different version".
-- Keyed by the library track's uid so a correction survives a database rebuild.
CREATE TABLE dl_verdicts (
  item_id   INTEGER NOT NULL REFERENCES dl_items(id) ON DELETE CASCADE,
  track_uid TEXT NOT NULL,
  verdict   TEXT NOT NULL CHECK (verdict IN ('same','different')),
  at        INTEGER NOT NULL,
  PRIMARY KEY (item_id, track_uid)
) WITHOUT ROWID;
