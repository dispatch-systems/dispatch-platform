-- The DSPs the games hub has been told of, and a deleted one's until the hub is told that too, so
-- nothing here goes with the DSP's own row. What the hub last took is kept as its hash (`said`),
-- with what it answered (`state`) and when: none until it takes one, nor from when it's told
-- something else until it answers.
CREATE TABLE IF NOT EXISTS games_hub_dsps (
    dsp_id TEXT PRIMARY KEY,
    said TEXT,
    state TEXT,
    taken_at INTEGER NOT NULL DEFAULT 0,
    gone INTEGER NOT NULL DEFAULT 0 CHECK (gone IN (0, 1))
) WITHOUT ROWID;
-- Whoever has opened the hub from a DSP, and whether the hub has been told of them.
CREATE TABLE IF NOT EXISTS games_hub_members (
    dsp_id TEXT NOT NULL REFERENCES games_hub_dsps(dsp_id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    told INTEGER NOT NULL DEFAULT 0 CHECK (told IN (0, 1)),
    PRIMARY KEY (dsp_id, user_id)
) WITHOUT ROWID;
-- Every DSP's short code, as the hub last took them: one row, or none as with `said` above.
CREATE TABLE IF NOT EXISTS games_hub_codes (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    said TEXT NOT NULL,
    taken_at INTEGER NOT NULL
);
