-- Keep private requests out of the previous release's queues and include
-- them in the current worker's indexed reads. The old indexes stay for rollback.
CREATE INDEX IF NOT EXISTS communications_automated_texts_ready
    ON communications_automated_texts(device, asked_at, key)
    WHERE text_id IS NULL AND (failed IS NULL OR failed='private_delivery_required') AND pending_audit IS NULL;
CREATE INDEX IF NOT EXISTS communications_automated_chat_ready
    ON communications_automated_chat(due_at, at, message_id)
    WHERE delivered_id IS NULL AND (failed IS NULL OR failed='private_delivery_required') AND pending_audit IS NULL;
CREATE INDEX IF NOT EXISTS communications_automated_texts_handoff
    ON communications_automated_texts(text_id) WHERE text_id IS NOT NULL;

-- A legacy manual retry would send the redacted conversation body to the phone.
CREATE TRIGGER IF NOT EXISTS phones_private_document_retry
BEFORE UPDATE OF status ON phones_texts
WHEN OLD.automation='private_document' AND NEW.status='waiting'
BEGIN
    SELECT RAISE(ABORT, 'private_document_retry');
END;

-- Phone polls should only visit messages that are ready for handoff.
CREATE INDEX IF NOT EXISTS phones_dispatch_outbox ON phones_texts(device_id,status_at)
    WHERE origin='dispatch' AND (status='waiting' OR status IS NULL);
