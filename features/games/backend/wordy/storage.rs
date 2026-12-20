//! Wordy's storage: its `games_wordy` table, in each DSP's own database, and the platform's
//! `games_wordy_days`. Only this crate writes SQL against them.
use dispatch_core::{
    Result,
    db::{Store, n, s},
};
use rusqlite::params;
use std::collections::HashMap;

/// What Wordy reads and writes: each day's word for the platform, and a DSP's guesses at it.
pub trait WordyStore {
    /// The word every DSP has on `day`, once the day has one.
    fn wordy_word(&self, day: &str) -> Result<Option<String>>;
    /// The last day before `day` that has a word.
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>>;
    /// How many days have had each word that any day has.
    fn wordy_words_used(&self) -> Result<HashMap<String, i64>>;
    /// Keeps `word` as `day`'s while the day has none and `used` days have had the word.
    /// Changes nothing when another day's pick got there first.
    fn keep_wordy_word(&self, day: &str, word: &str, used: i64) -> Result<()>;
    /// What `user` guessed on `day`, in order.
    fn wordy_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>>;
    /// Keeps `after` as what `user` guessed on `day` while `before` is still what is kept:
    /// false, changing nothing, when another guess got there first.
    fn keep_wordy_guesses(
        &self,
        dsp: &str,
        user: &str,
        day: &str,
        before: &[String],
        after: &[String],
    ) -> Result<bool>;
}
impl WordyStore for Store {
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
    fn wordy_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>> {
        let db = self.dsp(dsp)?;
        let row = db.one(
            "SELECT guesses FROM games_wordy WHERE user_id=? AND day=?",
            params![user, day],
        )?;
        Ok(row.map_or_else(Vec::new, |row| {
            s(&row, "guesses")
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        }))
    }
    fn keep_wordy_guesses(
        &self,
        dsp: &str,
        user: &str,
        day: &str,
        before: &[String],
        after: &[String],
    ) -> Result<bool> {
        let db = self.dsp(dsp)?;
        let kept = db.exec(
            "INSERT INTO games_wordy (user_id,day,guesses) VALUES (?1,?2,?3) \
             ON CONFLICT(user_id,day) DO UPDATE SET guesses=excluded.guesses \
             WHERE games_wordy.guesses=?4",
            params![user, day, after.join(" "), before.join(" ")],
        )?;
        Ok(kept == 1)
    }
}
