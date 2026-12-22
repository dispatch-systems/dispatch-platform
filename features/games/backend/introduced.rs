//! The games each member has been shown how to play: the `games_introduced` table, in each
//! DSP's own database. Only this crate writes SQL against it.
use dispatch_core::{
    Result,
    db::{Store, s},
};
use rusqlite::params;

pub trait IntroducedStore {
    /// The games `user` has been shown how to play, by address.
    fn introduced(&self, dsp: &str, user: &str) -> Result<Vec<String>>;
    /// Keeps that `user` has been shown how to play `game`: true the one time it is new, so
    /// of any number asking at once only one is told so.
    fn introduce(&self, dsp: &str, user: &str, game: &str) -> Result<bool>;
}
impl IntroducedStore for Store {
    fn introduced(&self, dsp: &str, user: &str) -> Result<Vec<String>> {
        let rows = self.dsp(dsp)?.all(
            "SELECT game FROM games_introduced WHERE user_id=?",
            params![user],
        )?;
        Ok(rows.iter().map(|row| s(row, "game").to_owned()).collect())
    }
    fn introduce(&self, dsp: &str, user: &str, game: &str) -> Result<bool> {
        let added = self.dsp(dsp)?.exec(
            "INSERT OR IGNORE INTO games_introduced (user_id,game) VALUES (?,?)",
            params![user, game],
        )?;
        Ok(added == 1)
    }
}

pub(super) fn forget_member(store: &Store, dsp: &str, user: &str) -> Result<()> {
    store
        .dsp(dsp)?
        .exec("DELETE FROM games_introduced WHERE user_id=?", [user])?;
    Ok(())
}
