-- What Games keeps for a DSP. Shipped migrations never change: add the next one instead.
-- Daily Word: what each member guessed each day, in order, a space between the words.
CREATE TABLE IF NOT EXISTS games_daily_word (
    user_id TEXT NOT NULL,
    day TEXT NOT NULL,
    guesses TEXT NOT NULL,
    PRIMARY KEY (user_id, day)
);
