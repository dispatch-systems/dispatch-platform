-- Every DSP opens the same numbered vault. Guesses and hints stay with the player.
CREATE TABLE IF NOT EXISTS games_vault_days (
    number INTEGER PRIMARY KEY,
    day TEXT NOT NULL UNIQUE,
    code TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS games_vault_players (
    dsp_id TEXT NOT NULL REFERENCES dsps(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    name TEXT NOT NULL,
    ranked INTEGER NOT NULL CHECK (ranked IN (0, 1)),
    played INTEGER NOT NULL DEFAULT 0,
    points INTEGER NOT NULL DEFAULT 0,
    streak INTEGER NOT NULL DEFAULT 0,
    best_streak INTEGER NOT NULL DEFAULT 0,
    solved_on TEXT,
    PRIMARY KEY (dsp_id, user_id)
) WITHOUT ROWID;
-- A player's day: their guesses and hints as JSON, and what the day scored
-- once it was over, none while it goes on.
CREATE TABLE IF NOT EXISTS games_vault_plays (
    dsp_id TEXT NOT NULL REFERENCES dsps(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    day TEXT NOT NULL,
    guesses TEXT NOT NULL,
    points INTEGER,
    PRIMARY KEY (dsp_id, user_id, day)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS games_vault_plays_day ON games_vault_plays (day);
