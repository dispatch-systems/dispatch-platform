-- One live invitation per notice. Only its digest is searchable. The encrypted
-- message credentials are retained for resend until the invitation closes.
CREATE TABLE IF NOT EXISTS conduct_links (
    writeup_id TEXT PRIMARY KEY REFERENCES conduct_writeups(id) ON DELETE CASCADE,
    digest TEXT NOT NULL UNIQUE,
    secret TEXT NOT NULL,
    revision INTEGER NOT NULL,
    copy_only INTEGER NOT NULL CHECK(copy_only IN (0,1)),
    destination TEXT NOT NULL,
    channel TEXT NOT NULL,
    attempts INTEGER NOT NULL DEFAULT 0,
    locked_until INTEGER NOT NULL DEFAULT 0,
    viewed_at TEXT
);

CREATE TABLE IF NOT EXISTS conduct_activity (
    seq INTEGER PRIMARY KEY,
    writeup_id TEXT NOT NULL REFERENCES conduct_writeups(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    action TEXT NOT NULL,
    at TEXT NOT NULL,
    actor TEXT,
    actor_id TEXT,
    channel TEXT,
    destination TEXT,
    delivery TEXT,
    comments TEXT
);
CREATE INDEX IF NOT EXISTS conduct_activity_notice ON conduct_activity(writeup_id,seq);

-- A refusal is a completed notice without a signature. No signed date is fabricated.
CREATE TABLE IF NOT EXISTS conduct_responses (
    writeup_id TEXT PRIMARY KEY REFERENCES conduct_writeups(id) ON DELETE CASCADE,
    refused_on TEXT,
    receipt TEXT NOT NULL UNIQUE,
    expires INTEGER NOT NULL
);
