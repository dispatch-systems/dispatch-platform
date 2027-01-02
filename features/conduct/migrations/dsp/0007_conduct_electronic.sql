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

-- A paper-only release must not replace a completed PDF with a photo, edit
-- a refusal or delete a completed writeup. Bind the PDF to the final revision.
CREATE UNIQUE INDEX IF NOT EXISTS conduct_writeups_revision ON conduct_writeups(id,revision);
CREATE TABLE IF NOT EXISTS conduct_responses (
    writeup_id TEXT PRIMARY KEY,
    revision INTEGER NOT NULL,
    refused_on TEXT,
    receipt TEXT NOT NULL UNIQUE,
    expires INTEGER NOT NULL,
    pdf BLOB NOT NULL,
    saved_id TEXT,
    saved_at INTEGER,
    FOREIGN KEY (writeup_id, revision) REFERENCES conduct_writeups(id, revision)
);

-- Paper-only releases do not know to retire a pending invitation when
-- editing a notice or keeping a photo. Current writers close it first.
CREATE TRIGGER IF NOT EXISTS conduct_close_old_revision
AFTER UPDATE OF revision ON conduct_writeups
WHEN NEW.revision <> OLD.revision
BEGIN
    INSERT INTO conduct_activity(writeup_id,revision,action,at,channel,destination)
        SELECT writeup_id,revision,'Edited',strftime('%Y-%m-%dT%H:%M:%fZ','now'),channel,destination
        FROM conduct_links WHERE writeup_id=OLD.id;
    DELETE FROM conduct_links WHERE writeup_id=OLD.id;
END;
