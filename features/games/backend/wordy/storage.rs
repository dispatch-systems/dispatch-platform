//! Wordy's shared answer for each day.
use dispatch_core::{
    Result,
    db::{Store, s},
};
use rusqlite::params;
use std::collections::HashSet;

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
