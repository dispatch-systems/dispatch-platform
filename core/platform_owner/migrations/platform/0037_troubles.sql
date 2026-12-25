-- What is broken now, at a DSP or on the server itself (no DSP), as the platform owner reads it,
-- and what ended in the last 12 hours, so one that comes back sooner isn't emailed again. A new
-- table only: the previous release never reads it.
CREATE TABLE IF NOT EXISTS troubles (
    id TEXT PRIMARY KEY,
    dsp_id TEXT,
    words TEXT NOT NULL,
    began_at INTEGER NOT NULL,
    ended_at INTEGER,
    emailed_at INTEGER
);
