-- Wordy's word on each day, the same at every DSP. Shipped migrations never change: add the
-- next one instead. A day's word is picked the first time any member opens the day, from the
-- words the fewest days have had.
CREATE TABLE IF NOT EXISTS games_wordy_days (
    day TEXT PRIMARY KEY,
    word TEXT NOT NULL
);
