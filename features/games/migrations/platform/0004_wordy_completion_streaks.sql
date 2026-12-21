-- Non-null points mark a completed game, including zero for a loss. The legacy
-- solved_on column now holds the latest completion, just as it does for Huey.
-- Consecutive days share the same date minus their position in the sequence.
WITH completed AS (
    SELECT dsp_id, user_id, day,
           julianday(day) - row_number() OVER (PARTITION BY dsp_id, user_id ORDER BY day) AS run
    FROM games_wordy_plays WHERE points IS NOT NULL
), runs AS (
    SELECT dsp_id, user_id, max(day) AS last_day, count(*) AS length
    FROM completed GROUP BY dsp_id, user_id, run
), history AS (
    SELECT *, max(length) OVER (PARTITION BY dsp_id, user_id) AS best,
           row_number() OVER (PARTITION BY dsp_id, user_id ORDER BY last_day DESC) AS latest
    FROM runs
)
UPDATE games_wordy_players AS p
SET solved_on = h.last_day, streak = h.length, best_streak = h.best
FROM history AS h
WHERE h.latest = 1 AND h.dsp_id = p.dsp_id AND h.user_id = p.user_id;
