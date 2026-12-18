-- [sync] Two analysed grids per track, and a per-track choice of which one Perform syncs to.
-- Reasoning: perform/core/SCHEMA.md "Static and dynamic grids".
--
-- The analysed row (source 'analyzed') carries both: `markers` = the dynamic grid (tempo markers or
-- one per beat; flags bit 2 = low confidence), and these columns = the static grid (one tempo from
-- the downbeat at static_first_beat_ms). On user/imported rows they may be NULL (static = the row
-- itself when it has no markers, else its least-squares constant fit).
ALTER TABLE beatgrids ADD COLUMN static_bpm REAL;
ALTER TABLE beatgrids ADD COLUMN static_first_beat_ms REAL;
ALTER TABLE beatgrids ADD COLUMN static_confidence REAL;

-- Which grid Perform plays, loops, jumps, quantizes and syncs this track to; NULL = the app's default
-- (setting 'perform.sync_grid', "static" unless changed).
ALTER TABLE tracks ADD COLUMN sync_grid TEXT CHECK (sync_grid IN ('static','dynamic'));
