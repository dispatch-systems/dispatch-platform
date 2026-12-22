-- Opening a DSP asks whether the same visit was logged in the last half hour, a change
-- logged once asks the same of its record, and Diagnostics asks which DSPs loaded fixtures.
-- Each names a DSP and an action, and audit_dsp_time answered them by walking every event
-- the DSP has, a year of them. This index finds the action's own events, newest by time.
-- The previous release never reads it.
CREATE INDEX IF NOT EXISTS audit_dsp_action ON audit(dsp_id,action,at);
