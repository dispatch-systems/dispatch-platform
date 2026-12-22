-- A platform owner's own account at one DSP: inside that DSP, what they do is that person's.
-- A platform owner has at most one, and a DSP's person is at most one platform owner's.
CREATE TABLE IF NOT EXISTS account_links (
    owner_id TEXT PRIMARY KEY,
    dsp_id TEXT NOT NULL,
    member_id TEXT NOT NULL,
    linked_at TEXT NOT NULL,
    UNIQUE (dsp_id, member_id)
);
