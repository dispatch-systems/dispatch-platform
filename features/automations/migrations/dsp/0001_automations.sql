-- What Automations keeps for a DSP. Shipped migrations never change: add the next one instead.
-- Each automation: the template it was made from, when it sends each day in the DSP's own time,
-- whether backups get it too, the connected phone it sends from by Dispatch Phone's ID for it
-- (`phone`, empty until one is chosen), what it says, and since when it has stood as it is (`since`): a
-- day's send whose time came before that isn't owed.
CREATE TABLE IF NOT EXISTS automations (
    id TEXT PRIMARY KEY,
    template TEXT NOT NULL,
    name TEXT NOT NULL,
    enabled INTEGER NOT NULL DEFAULT 0,
    send_at TEXT NOT NULL,
    backups INTEGER NOT NULL DEFAULT 0,
    phone TEXT NOT NULL DEFAULT '',
    message TEXT NOT NULL,
    since INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
-- Each day's run of one, once a day: reading the schedule first, then sent, or skipped and why.
CREATE TABLE IF NOT EXISTS automations_runs (
    id TEXT PRIMARY KEY,
    automation_id TEXT NOT NULL REFERENCES automations (id),
    day TEXT NOT NULL,
    status TEXT NOT NULL,
    reason TEXT,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    UNIQUE (automation_id, day)
);
-- Whom a run wrote to, under the name the schedule or the DSP knows them by: the text asked of
-- Dispatch Phone by its key, or why none was (`left_out`).
CREATE TABLE IF NOT EXISTS automations_texts (
    key TEXT PRIMARY KEY,
    run_id TEXT NOT NULL REFERENCES automations_runs (id),
    name TEXT NOT NULL,
    body TEXT NOT NULL,
    left_out TEXT
);
CREATE INDEX IF NOT EXISTS automations_texts_run ON automations_texts (run_id);
