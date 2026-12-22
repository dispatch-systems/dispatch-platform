-- Communications' migration 29: the videos kept on their phones that someone asked for, by when
-- (`wanted_at`), and those whose bytes came, by when (`fetched_at`), found without reading every
-- text a phone ever had. Additive: shipped migrations never change.
CREATE INDEX IF NOT EXISTS phones_files_wanted
    ON phones_files (wanted_at) WHERE on_phone=1 AND sha256 IS NULL AND gone_at IS NULL;
CREATE INDEX IF NOT EXISTS phones_files_fetched
    ON phones_files (fetched_at) WHERE on_phone=1 AND fetched_at IS NOT NULL;
