//! Daily Word's storage: its `games_daily_word` table, in each DSP's own database.
//! Only this crate writes SQL against it.
use dispatch_core::{
    Result,
    db::{Store, s},
};
use rusqlite::params;

/// What Daily Word reads and writes for one DSP.
pub trait DailyWordStore {
    /// What `user` guessed on `day`, in order.
    fn daily_word_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>>;
    fn keep_daily_word_guesses(
        &self,
        dsp: &str,
        user: &str,
        day: &str,
        guesses: &[String],
    ) -> Result<()>;
}
impl DailyWordStore for Store {
    fn daily_word_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>> {
        let db = self.dsp(dsp)?;
        let row = db.one(
            "SELECT guesses FROM games_daily_word WHERE user_id=? AND day=?",
            params![user, day],
        )?;
        Ok(row.map_or_else(Vec::new, |row| {
            s(&row, "guesses")
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        }))
    }
    fn keep_daily_word_guesses(
        &self,
        dsp: &str,
        user: &str,
        day: &str,
        guesses: &[String],
    ) -> Result<()> {
        let db = self.dsp(dsp)?;
        db.exec(
            "INSERT INTO games_daily_word (user_id,day,guesses) VALUES (?,?,?) \
             ON CONFLICT(user_id,day) DO UPDATE SET guesses=excluded.guesses",
            params![user, day, guesses.join(" ")],
        )?;
        Ok(())
    }
}
