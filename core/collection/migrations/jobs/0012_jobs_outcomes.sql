-- Diagnostics asks for the outcome each DSP's collection of each kind ended with last, which a
-- run that was tried again may have ended after newer ones did. Nothing prunes the jobs, so
-- jobs_outcomes finds it without reading them all. The previous release never reads it.
CREATE INDEX IF NOT EXISTS jobs_outcomes ON jobs(dsp_id,kind,completed_at DESC) WHERE status IN ('succeeded','failed');
