-- A receipt commits with a message's audit event. Only Communications uses it,
-- and only until the DSP queue has been released.
CREATE TABLE IF NOT EXISTS communications_audit_receipts (
    dsp_id TEXT NOT NULL REFERENCES dsps(id) ON DELETE CASCADE,
    receipt TEXT NOT NULL,
    PRIMARY KEY (dsp_id, receipt)
) WITHOUT ROWID;
