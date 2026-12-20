//! Wordy's storage: its `games_wordy` table, in each DSP's own database.
//! Only this crate writes SQL against it.
use dispatch_core::{
    Result,
    db::{Store, s},
};
use rusqlite::params;

/// What Wordy reads and writes for one DSP.
pub trait WordyStore {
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
