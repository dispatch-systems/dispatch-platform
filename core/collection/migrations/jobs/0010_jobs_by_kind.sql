-- The Collectors page, a feature's own page and its status polls ask for a DSP's newest job
-- of one kind, or whether one is still unfinished. jobs_dsp answered them by walking the
-- DSP's jobs of every kind, all it ever had when none is unfinished, and nothing prunes
-- them. jobs_kind finds a kind's newest job; jobs_active holds only the unfinished ones, the
-- statuses job_statuses!(active) names. The previous release never reads either.
CREATE INDEX IF NOT EXISTS jobs_kind ON jobs(dsp_id,kind,created_at DESC);
CREATE INDEX IF NOT EXISTS jobs_active ON jobs(dsp_id,kind,created_at DESC) WHERE status IN ('queued','running','waiting_verification');
