-- One failure streak per phone. Its deadline survives restarts and the SMS budget rolling over.
CREATE TABLE IF NOT EXISTS phones_sms_pauses (
    device_id TEXT PRIMARY KEY REFERENCES phones_devices(id) ON DELETE CASCADE,
    failed_at INTEGER NOT NULL,
    until INTEGER NOT NULL
);
