//! Wordy's shared answer for each day, and how its players' streaks are read.
use dispatch_core::{
    Result,
    db::{Store, s},
};
use rusqlite::params;
use std::collections::HashSet;

/// Older releases read and maintain the players' solve streaks. Count completed plays
/// directly so losses saved on either side of a rollback count without a backfill.
/// CROSS JOIN keeps each active day on the outside of the loop so SQLite can
/// look up the preceding day by the complete (DSP, player, day) key.
pub(super) const STREAK: &str = "(WITH RECURSIVE run(day) AS (
    SELECT max(day) FROM games_wordy_plays
    WHERE dsp_id=p.dsp_id AND user_id=p.user_id AND day>=?3 AND points IS NOT NULL
    UNION ALL
    SELECT d.day FROM run CROSS JOIN games_wordy_plays d
    WHERE d.dsp_id=p.dsp_id AND d.user_id=p.user_id
      AND d.day=date(run.day,'-1 day') AND d.points IS NOT NULL
) SELECT count(day) FROM run)";

/// Only the member's own stats need their whole history. Consecutive completed
/// days share the same date minus their position in the sequence.
pub(super) const STANDING: &str = "WITH completed AS (
    SELECT day, julianday(day) - row_number() OVER (ORDER BY day) AS run
    FROM games_wordy_plays WHERE dsp_id=?1 AND user_id=?2 AND points IS NOT NULL
), runs AS (
    SELECT max(day) AS last_day, count(*) AS length FROM completed GROUP BY run
)
SELECT played, points, coalesce(max(length),0) AS best_streak,
       coalesce(max(length) FILTER (WHERE last_day>=?3),0) AS streak
FROM games_wordy_players LEFT JOIN runs ON true
WHERE dsp_id=?1 AND user_id=?2 GROUP BY dsp_id,user_id";

pub trait WordyStore {
    fn wordy_number(&self, day: &str) -> Result<i64>;
    /// The word every DSP has on `day`, once the day has one.
    fn wordy_word(&self, day: &str) -> Result<Option<String>>;
    /// The last day before `day` that has a word.
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>>;
    /// Every assigned answer, including days nobody opened.
    fn wordy_words_used(&self) -> Result<HashSet<String>>;
    /// Assigns an unused word to an unassigned day in one statement.
    /// Changes nothing when another day's pick got there first.
    fn keep_wordy_word(&self, day: &str, word: &str) -> Result<()>;
}
impl WordyStore for Store {
    fn wordy_number(&self, day: &str) -> Result<i64> {
        self.platform
            .count("SELECT count(*) FROM games_wordy_days WHERE day<=?", [day])
    }
    fn wordy_word(&self, day: &str) -> Result<Option<String>> {
        let row = self
            .platform
            .one("SELECT word FROM games_wordy_days WHERE day=?", [day])?;
        Ok(row.map(|row| s(&row, "word").to_owned()))
    }
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>> {
        let row = self.platform.one(
            "SELECT day FROM games_wordy_days WHERE day<? ORDER BY day DESC LIMIT 1",
            [day],
        )?;
        Ok(row.map(|row| s(&row, "day").to_owned()))
    }
    fn wordy_words_used(&self) -> Result<HashSet<String>> {
        let rows: Vec<(String,)> = self
            .platform
            .query_as("SELECT word FROM games_wordy_days", [])?;
        Ok(rows.into_iter().map(|(word,)| word).collect())
    }
    fn keep_wordy_word(&self, day: &str, word: &str) -> Result<()> {
        self.platform.exec(
            "INSERT INTO games_wordy_days (day,word) SELECT ?1,?2 \
             WHERE NOT EXISTS (SELECT 1 FROM games_wordy_days WHERE day=?1 OR word=?2)",
            params![day, word],
        )?;
        Ok(())
    }
}
