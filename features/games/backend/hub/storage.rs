//! What the hub has been told: the `games_hub_*` tables, in the platform's database. Only this
//! crate writes SQL against them.
use dispatch_core::{
    Result,
    db::{Store, now},
};
use rusqlite::params;

/// The hub's own answer for a DSP whose Games are off, which nobody can open it from.
const OFF: &str = "off";

/// What the hub last took of something, by its hash, and when.
pub(super) struct Taken {
    said: Option<String>,
    at: i64,
}
impl Taken {
    /// Whether it has since taken `said`, less than a day ago.
    pub(super) fn holds(&self, said: &str) -> bool {
        const DAY: i64 = 24 * 60 * 60 * 1000;
        self.said.as_deref() == Some(said) && now() - self.at < DAY
    }
}

pub(super) trait HubStore {
    /// The DSPs the hub has been told of or is to be, and whether each is deleted since.
    fn hub_dsps(&self) -> Result<Vec<(String, bool)>>;
    /// Keeps that the hub is being told of `dsp`, so it's told of its deletion too: until it
    /// answers, what it holds of it is unknown.
    fn hub_telling(&self, dsp: &str) -> Result<()>;
    /// What it last took of `dsp`, and whether that is deleted: none where it isn't told of it.
    fn hub_dsp(&self, dsp: &str) -> Result<Option<(Taken, bool)>>;
    /// Whoever has opened the hub from `dsp`.
    fn hub_members(&self, dsp: &str) -> Result<Vec<String>>;
    /// Has the hub told of `user`, who is opening it from `dsp`, unless it has been.
    fn hub_arrives(&self, dsp: &str, user: &str) -> Result<()>;
    /// Whether the hub is sure to know `user` there, and to have the DSP's Games as on.
    fn hub_knows(&self, dsp: &str, user: &str) -> Result<bool>;
    /// Keeps that the hub took `said` of `dsp`, which named `named` and left `left` out, and
    /// answered `state`.
    fn hub_took(
        &self,
        dsp: &str,
        said: &str,
        named: &[String],
        left: &[String],
        state: &str,
    ) -> Result<()>;
    /// Forgets a deleted DSP, once the hub has been told.
    fn hub_ended(&self, dsp: &str) -> Result<()>;
    /// The DSPs' short codes, as it last took them.
    fn hub_codes(&self) -> Result<Option<Taken>>;
    /// Keeps that it's being told them, as `hub_telling` does.
    fn hub_telling_codes(&self) -> Result<()>;
    fn hub_took_codes(&self, said: &str) -> Result<()>;
}
impl HubStore for Store {
    fn hub_dsps(&self) -> Result<Vec<(String, bool)>> {
        self.platform
            .query_as("SELECT dsp_id,gone FROM games_hub_dsps", [])
    }
    fn hub_telling(&self, dsp: &str) -> Result<()> {
        self.platform.exec(
            "INSERT INTO games_hub_dsps (dsp_id) VALUES (?) \
             ON CONFLICT (dsp_id) DO UPDATE SET said=NULL",
            [dsp],
        )?;
        Ok(())
    }
    fn hub_dsp(&self, dsp: &str) -> Result<Option<(Taken, bool)>> {
        let row: Option<(Option<String>, i64, bool)> = self.platform.one_as(
            "SELECT said,taken_at,gone FROM games_hub_dsps WHERE dsp_id=?",
            [dsp],
        )?;
        Ok(row.map(|(said, at, gone)| (Taken { said, at }, gone)))
    }
    fn hub_members(&self, dsp: &str) -> Result<Vec<String>> {
        let rows: Vec<(String,)> = self.platform.query_as(
            "SELECT user_id FROM games_hub_members WHERE dsp_id=?",
            [dsp],
        )?;
        Ok(rows.into_iter().map(|(user,)| user).collect())
    }
    fn hub_arrives(&self, dsp: &str, user: &str) -> Result<()> {
        self.platform.exec(
            "INSERT OR IGNORE INTO games_hub_dsps (dsp_id) VALUES (?)",
            [dsp],
        )?;
        self.platform.exec(
            "INSERT OR IGNORE INTO games_hub_members (dsp_id,user_id) VALUES (?,?)",
            [dsp, user],
        )?;
        // Said again even where nothing else changed, as for someone who left and is back.
        self.platform.exec(
            "UPDATE games_hub_dsps SET said=NULL WHERE dsp_id=? AND EXISTS (\
             SELECT 1 FROM games_hub_members m \
             WHERE m.dsp_id=games_hub_dsps.dsp_id AND m.user_id=? AND m.told=0)",
            [dsp, user],
        )?;
        Ok(())
    }
    fn hub_knows(&self, dsp: &str, user: &str) -> Result<bool> {
        Ok(self.platform.count(
            "SELECT count(*) FROM games_hub_members m JOIN games_hub_dsps d USING (dsp_id) \
             WHERE m.dsp_id=? AND m.user_id=? AND m.told=1 AND d.said IS NOT NULL AND d.state<>?",
            [dsp, user, OFF],
        )? > 0)
    }
    fn hub_took(
        &self,
        dsp: &str,
        said: &str,
        named: &[String],
        left: &[String],
        state: &str,
    ) -> Result<()> {
        self.platform.exec(
            "UPDATE games_hub_dsps SET said=?,state=?,taken_at=? WHERE dsp_id=? AND gone=0",
            params![said, state, now(), dsp],
        )?;
        self.platform.exec(
            "UPDATE games_hub_members SET told=1 WHERE dsp_id=? \
             AND user_id IN (SELECT value FROM json_each(?))",
            [dsp, &serde_json::to_string(named)?],
        )?;
        self.platform.exec(
            "DELETE FROM games_hub_members WHERE dsp_id=? \
             AND user_id IN (SELECT value FROM json_each(?))",
            [dsp, &serde_json::to_string(left)?],
        )?;
        Ok(())
    }
    fn hub_ended(&self, dsp: &str) -> Result<()> {
        self.platform.exec(
            "DELETE FROM games_hub_dsps WHERE dsp_id=? AND gone=1",
            [dsp],
        )?;
        Ok(())
    }
    fn hub_codes(&self) -> Result<Option<Taken>> {
        let row: Option<(String, i64)> = self
            .platform
            .one_as("SELECT said,taken_at FROM games_hub_codes", [])?;
        Ok(row.map(|(said, at)| Taken {
            said: Some(said),
            at,
        }))
    }
    fn hub_telling_codes(&self) -> Result<()> {
        self.platform.exec("DELETE FROM games_hub_codes", [])?;
        Ok(())
    }
    fn hub_took_codes(&self, said: &str) -> Result<()> {
        self.platform.exec(
            "INSERT INTO games_hub_codes (id,said,taken_at) VALUES (1,?,?) \
             ON CONFLICT (id) DO UPDATE SET said=excluded.said,taken_at=excluded.taken_at",
            params![said, now()],
        )?;
        Ok(())
    }
}

/// Keeps that `dsp` is deleted, where the hub was told of it, until it is told that too.
pub(crate) fn forget_dsp(store: &Store, dsp: &str) -> Result<()> {
    store
        .platform
        .exec("DELETE FROM games_hub_members WHERE dsp_id=?", [dsp])?;
    store
        .platform
        .exec("UPDATE games_hub_dsps SET gone=1 WHERE dsp_id=?", [dsp])?;
    Ok(())
}

pub(crate) fn forget_member(store: &Store, dsp: &str, user: &str) -> Result<()> {
    store.platform.exec(
        "DELETE FROM games_hub_members WHERE dsp_id=? AND user_id=?",
        [dsp, user],
    )?;
    Ok(())
}
