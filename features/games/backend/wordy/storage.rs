//! Wordy's shared answer for each day.
use dispatch_core::{
    Result,
    db::{Store, n, s},
};
use rusqlite::params;
use std::collections::HashMap;

pub trait WordyStore {
    fn wordy_number(&self, day: &str) -> Result<i64>;
    /// The word every DSP has on `day`, once the day has one.
    fn wordy_word(&self, day: &str) -> Result<Option<String>>;
    /// The last day before `day` that has a word.
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>>;
    /// How many days have had each word that any day has.
    fn wordy_words_used(&self) -> Result<HashMap<String, i64>>;
    /// Keeps `word` as `day`'s while the day has none and `used` days have had the word.
    /// Changes nothing when another day's pick got there first.
    fn keep_wordy_word(&self, day: &str, word: &str, used: i64) -> Result<()>;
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
    fn wordy_words_used(&self) -> Result<HashMap<String, i64>> {
        let rows = self.platform.all(
            "SELECT word, count(*) AS days FROM games_wordy_days GROUP BY word",
            [],
        )?;
        Ok(rows
            .iter()
            .map(|row| (s(row, "word").to_owned(), n(row, "days")))
            .collect())
    }
    fn keep_wordy_word(&self, day: &str, word: &str, used: i64) -> Result<()> {
        self.platform.exec(
            "INSERT INTO games_wordy_days (day,word) SELECT ?1,?2 \
             WHERE NOT EXISTS (SELECT 1 FROM games_wordy_days WHERE day=?1) \
             AND (SELECT count(*) FROM games_wordy_days WHERE word=?2)=?3",
            params![day, word, used],
        )?;
        Ok(())
    }
}
