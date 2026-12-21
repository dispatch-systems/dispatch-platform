-- Each shared daily palette is kept in round order, including the name and target at the time.
CREATE TABLE IF NOT EXISTS games_huey_days (
    day TEXT NOT NULL,
    turn INTEGER NOT NULL,
    name TEXT NOT NULL,
    hex TEXT NOT NULL,
    PRIMARY KEY (day, turn)
) WITHOUT ROWID;

-- Huey's players at every DSP and what each guessed each day, for the leaderboard they share.
-- Shipped migrations never change: add the next one instead.
-- A player is one of a DSP's accounts. `name` is how other DSPs see them, `ranked` whether the
-- leaderboard lists them, `solved_on` the last day they completed, which `streak` runs up to.
CREATE TABLE IF NOT EXISTS games_huey_players (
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
-- A player's day: their guesses in order, a space between the hex values, and what the day scored
-- once it was over, none while it goes on.
CREATE TABLE IF NOT EXISTS games_huey_plays (
    dsp_id TEXT NOT NULL REFERENCES dsps(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL,
    day TEXT NOT NULL,
    guesses TEXT NOT NULL,
    points INTEGER,
    PRIMARY KEY (dsp_id, user_id, day)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS games_huey_plays_day ON games_huey_plays (day);
