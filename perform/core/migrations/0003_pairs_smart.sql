-- [library] "Mixes well with" pairs, and indexes for smart playlists.
-- Reasoning: perform/core/SCHEMA.md "Pairs" and "Smart playlists".

-- A pair is two tracks the DJ says blend well, directional: from (A, playing) -> to (B, coming in).
-- Only the DJ makes or confirms pairs: `suggested` rows (from set history) are never shown as pairs until
-- confirmed, and `dismissed` rows remember a "no" so the same suggestion doesn't come back.
CREATE TABLE pairs (
  id            INTEGER PRIMARY KEY,
  uid           TEXT NOT NULL UNIQUE,
  from_track_id INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  to_track_id   INTEGER NOT NULL REFERENCES tracks(id) ON DELETE CASCADE,
  status        TEXT NOT NULL DEFAULT 'confirmed' CHECK (status IN ('confirmed','suggested','dismissed')),
  source        TEXT NOT NULL DEFAULT 'user' CHECK (source IN ('user','perform','history')),
  note          TEXT,                       -- "B's intro over A's outro"
  exit_ms       REAL,                       -- where A is when B comes in (A's mix-out point)
  entry_ms      REAL,                       -- where B starts (B's mix-in point)
  exit_cue      TEXT,                       -- optional cue reference on A: "hot:C", "memory:Outro", "load"
  entry_cue     TEXT,                       -- optional cue reference on B
  evidence      TEXT,                       -- JSON: why it was suggested (set, play times)
  created_at    INTEGER NOT NULL,
  updated_at    INTEGER NOT NULL,
  CHECK (from_track_id <> to_track_id),
  UNIQUE (from_track_id, to_track_id)
);
CREATE INDEX pairs_to ON pairs(to_track_id, status);
CREATE INDEX pairs_status ON pairs(status, updated_at);

CREATE TRIGGER changes_pair_ins AFTER INSERT ON pairs BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('pair', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_pair_upd AFTER UPDATE ON pairs BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('pair', new.id, 'upsert', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;
CREATE TRIGGER changes_pair_del AFTER DELETE ON pairs BEGIN
  INSERT INTO changes(entity, entity_id, op, at) VALUES ('pair', old.id, 'delete', CAST(unixepoch('subsec') * 1000 AS INTEGER));
END;

-- Smart playlists (playlists.kind = 'smart', rules in playlists.smart) filter on these.
CREATE INDEX tracks_bpm  ON tracks(bpm);
CREATE INDEX tracks_year ON tracks(year);
CREATE INDEX tracks_key  ON tracks(key);
CREATE INDEX plays_track_at ON plays(track_id, at);
CREATE INDEX track_tags_confirmed ON track_tags(tag_id, track_id) WHERE status = 'confirmed';
