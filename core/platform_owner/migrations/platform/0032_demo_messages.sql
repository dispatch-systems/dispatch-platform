-- What the platform owner and whoever asked for a demo wrote each other about a request, in the
-- order written: `out` the owner's replies, `in` their answers. `email_key` is what an answering
-- email is known by, its own ID or, without one, a digest of it, so one delivered twice is kept
-- once; `message_id` is that ID where it has one, for the reply that answers it. `mail_id` is a
-- reply's message in the outbox, and `state` how sending it went.
CREATE TABLE IF NOT EXISTS demo_messages (
    id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL REFERENCES demo_requests(id),
    direction TEXT NOT NULL,
    author TEXT NOT NULL,
    body TEXT NOT NULL,
    attachments INTEGER NOT NULL DEFAULT 0,
    email_key TEXT,
    message_id TEXT,
    mail_id TEXT,
    state TEXT NOT NULL DEFAULT 'sent',
    written_at TEXT NOT NULL,
    UNIQUE (request_id, email_key)
);
CREATE INDEX IF NOT EXISTS demo_messages_request ON demo_messages(request_id, written_at);
CREATE INDEX IF NOT EXISTS demo_messages_mail ON demo_messages(mail_id) WHERE mail_id IS NOT NULL;

-- The notices the outbox holds about a request, emailed to the platform owners as it came and as
-- each answer to it did, which say what was written: deleting the request takes them with it.
CREATE TABLE IF NOT EXISTS demo_notices (
    mail_id TEXT PRIMARY KEY,
    request_id TEXT NOT NULL REFERENCES demo_requests(id)
);
CREATE INDEX IF NOT EXISTS demo_notices_request ON demo_notices(request_id);
