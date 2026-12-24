//! Automations's storage, in each DSP's own database: its automations, each day's run of one,
//! and whom a run wrote to. Only this crate writes SQL against them.
use crate::api::types::Channel;
use dispatch_core::{
    Error, Result,
    db::{Db, FromRow, Row, Store, migrations::add_column},
    foundation::crypto,
};
use rusqlite::params;

/// Replaying the migration after a rollback keeps existing choices and history.
pub(crate) fn add_delivery(db: &Db) -> Result<()> {
    add_column(db, "automations", "options", "TEXT NOT NULL DEFAULT '{}'")?;
    add_column(
        db,
        "automations_texts",
        "channel",
        "TEXT NOT NULL DEFAULT 'sms'",
    )
}

/// One made as "Weekly schedule" takes the name its template has now. Nobody names their own.
pub(crate) fn rename_weekly(db: &Db) -> Result<()> {
    db.exec(
        "UPDATE automations SET name=? WHERE template=? AND name='Weekly schedule'",
        params![
            super::templates::NEXT_WEEK.name,
            super::templates::NEXT_WEEK.id
        ],
    )?;
    Ok(())
}

/// An automation, as kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Automation {
    pub id: String,
    /// The template it was made from, by its ID.
    pub template: String,
    pub name: String,
    pub enabled: bool,
    /// When it sends each day, HH:MM in the DSP's own time.
    pub send_at: String,
    /// Whether backups get it too.
    pub backups: bool,
    /// The connected phone it sends from, by its ID: empty until one is chosen.
    pub phone: String,
    pub message: String,
    pub options: crate::api::types::Options,
    /// Since when it has been on and sending at `send_at`: a day's send due before isn't owed.
    pub since: i64,
}
impl FromRow for Automation {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let mut options: crate::api::types::Options =
            serde_json::from_str(&row.get::<String>("options")?)?;
        let legacy: String = row.get("phone")?;
        if !legacy.is_empty() {
            options.delivery.phone = legacy;
        }
        Ok(Self {
            id: row.get("id")?,
            template: row.get("template")?,
            name: row.get("name")?,
            enabled: row.get("enabled")?,
            send_at: row.get("send_at")?,
            backups: row.get("backups")?,
            phone: options.delivery.phone.clone(),
            message: row.get("message")?,
            options,
            since: row.get("since")?,
        })
    }
}

/// What someone sets of an automation, as they make or change it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    pub name: String,
    pub enabled: bool,
    pub send_at: String,
    pub backups: bool,
    pub phone: String,
    pub message: String,
    pub options: crate::api::types::Options,
}

impl Written {
    // A server rolled back to daily SMS only must never text a Slack recipient, use
    // the default line for an override, or run a weekly schedule every evening.
    fn stored(&self, template: &str) -> Result<(&str, String)> {
        let mut options = self.options.clone();
        options.delivery.phone.clone_from(&self.phone);
        let legacy = template == super::templates::SHIFT_REMINDER.id
            && options.delivery.method == crate::api::types::Method::Sms
            && options.overrides.is_empty();
        Ok((
            if legacy { &self.phone } else { "" },
            serde_json::to_string(&options)?,
        ))
    }
}

/// A run still reading the schedule before it sends.
pub const READING: &str = "reading";
pub const SENT: &str = "sent";
pub const SKIPPED: &str = "skipped";

/// One day's run of an automation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub manual_by: Option<String>,
    pub id: String,
    pub automation_id: String,
    /// The day it ran, YYYY-MM-DD in the DSP's own time.
    pub day: String,
    /// `READING`, `SENT` or `SKIPPED`.
    pub status: String,
    /// Why it was skipped.
    pub reason: Option<String>,
    pub started_at: i64,
}
impl FromRow for Run {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            manual_by: row.get("manual_by")?,
            automation_id: row.get("automation_id")?,
            day: row.get("day")?,
            status: row.get("status")?,
            reason: row.get("reason")?,
            started_at: row.get("started_at")?,
        })
    }
}

/// Someone a run wrote to: the text asked of Dispatch Phone by `key`, or why none was.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub key: String,
    pub run_id: String,
    pub name: String,
    pub body: String,
    pub channel: Channel,
    pub left_out: Option<String>,
}
impl FromRow for Text {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            key: row.get("key")?,
            run_id: row.get("run_id")?,
            name: row.get("name")?,
            body: row.get("body")?,
            // One this version doesn't know, as after a rollback, is shown as a text.
            channel: Channel::parse(&row.get::<String>("channel")?).unwrap_or(Channel::Sms),
            left_out: row.get("left_out")?,
        })
    }
}

/// What tells how a text went, without what it says: the key it was asked by, or that
/// it wasn't.
pub struct Ask {
    pub key: String,
    pub left_out: bool,
}
impl From<&Text> for Ask {
    fn from(text: &Text) -> Self {
        Self {
            key: text.key.clone(),
            left_out: text.left_out.is_some(),
        }
    }
}
impl FromRow for Ask {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            key: row.get("key")?,
            left_out: row.get("left_out")?,
        })
    }
}

/// What Automations reads and writes for one DSP.
pub trait AutomationsStore {
    /// The DSP's automations, the earliest made first.
    fn automations(&self, dsp: &str) -> Result<Vec<Automation>>;
    /// The automation `id`: refused as `automations_not_found` for none.
    fn automation(&self, dsp: &str, id: &str) -> Result<Automation>;
    /// Makes one from `template`, by the member `by`, at `at`.
    fn add_automation(
        &self,
        dsp: &str,
        template: &str,
        written: &Written,
        by: &str,
        at: i64,
    ) -> Result<Automation>;
    /// Changes the automation `id` to `written` at `at`: switched on, or sending at another
    /// time, it stands as it is from then, so today's send isn't owed if its time has passed.
    fn change_automation(
        &self,
        dsp: &str,
        id: &str,
        written: &Written,
        at: i64,
    ) -> Result<Automation>;
    /// Deletes the automation `id` with its runs.
    fn delete_automation(&self, dsp: &str, id: &str) -> Result<()>;
    /// The automation's run of `day`, if it had one.
    fn automation_run_on(&self, dsp: &str, automation: &str, day: &str) -> Result<Option<Run>>;
    /// The automation's run `id`: refused as `not_found` when it has none.
    fn automation_run(&self, dsp: &str, automation: &str, id: &str) -> Result<Run>;
    /// The automation's runs, the latest first, at most `most`.
    fn automation_runs(&self, dsp: &str, automation: &str, most: usize) -> Result<Vec<Run>>;
    /// Each automation's latest run.
    fn latest_automation_runs(&self, dsp: &str) -> Result<Vec<Run>>;
    /// The runs still reading the schedule.
    fn reading_automation_runs(&self, dsp: &str) -> Result<Vec<Run>>;
    /// Starts the automation's run of `day` at `at`, reading the schedule.
    fn start_automation_run(&self, dsp: &str, automation: &str, day: &str, at: i64) -> Result<Run>;
    /// Ends the run `id` at `at` as `status`, skipped for `reason`.
    fn finish_automation_run(
        &self,
        dsp: &str,
        id: &str,
        status: &str,
        reason: Option<&str>,
        at: i64,
    ) -> Result<()>;
    /// Keeps someone a run wrote to.
    fn add_automation_text(&self, dsp: &str, text: &Text) -> Result<()>;
    /// Whom the run `run` wrote to, in the order written.
    fn automation_texts(&self, dsp: &str, run: &str) -> Result<Vec<Text>>;
    /// The same, without whom each is to or what it says.
    fn automation_asks(&self, dsp: &str, run: &str) -> Result<Vec<Ask>>;
}
impl AutomationsStore for Store {
    fn automations(&self, dsp: &str) -> Result<Vec<Automation>> {
        self.dsp(dsp)?
            .query_as("SELECT * FROM automations ORDER BY created_at,id", [])
    }
    fn automation(&self, dsp: &str, id: &str) -> Result<Automation> {
        self.dsp(dsp)?
            .one_as("SELECT * FROM automations WHERE id=?", [id])?
            .ok_or_else(|| Error::new("automations_not_found", 404))
    }
    fn add_automation(
        &self,
        dsp: &str,
        template: &str,
        written: &Written,
        by: &str,
        at: i64,
    ) -> Result<Automation> {
        let id = crypto::id("auto")?;
        let (phone, options) = written.stored(template)?;
        self.dsp(dsp)?.exec(
            "INSERT INTO automations \
             (id,template,name,enabled,send_at,backups,message,since,created_by,created_at,phone,options) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?8,?10,?11)",
            params![
                id,
                template,
                written.name,
                written.enabled,
                written.send_at,
                written.backups,
                written.message,
                at,
                by,
                phone, options
            ],
        )?;
        self.automation(dsp, &id)
    }
    fn change_automation(
        &self,
        dsp: &str,
        id: &str,
        written: &Written,
        at: i64,
    ) -> Result<Automation> {
        let before = self.automation(dsp, id)?;
        let (phone, options) = written.stored(&before.template)?;
        self.dsp(dsp)?.exec(
            "UPDATE automations SET \
             since=CASE WHEN (enabled=0 AND ?2) OR send_at<>?3 OR ?10 THEN ?6 ELSE since END, \
             name=?1,enabled=?2,send_at=?3,backups=?4,message=?5,phone=?8,options=?9 WHERE id=?7",
            params![
                written.name,
                written.enabled,
                written.send_at,
                written.backups,
                written.message,
                at,
                id,
                phone,
                options,
                before.options.weekday != written.options.weekday
            ],
        )?;
        self.automation(dsp, id)
    }
    fn delete_automation(&self, dsp: &str, id: &str) -> Result<()> {
        let db = self.dsp(dsp)?;
        db.transaction(|| {
            db.exec(
                "DELETE FROM automations_texts WHERE run_id IN \
                 (SELECT id FROM automations_runs WHERE automation_id=?)",
                [id],
            )?;
            db.exec("DELETE FROM automations_runs WHERE automation_id=?", [id])?;
            db.exec("DELETE FROM automations WHERE id=?", [id])?;
            Ok(())
        })
    }
    fn automation_run_on(&self, dsp: &str, automation: &str, day: &str) -> Result<Option<Run>> {
        self.dsp(dsp)?.one_as(
            "SELECT * FROM automations_runs WHERE automation_id=? AND day=?",
            [automation, day],
        )
    }
    fn automation_run(&self, dsp: &str, automation: &str, id: &str) -> Result<Run> {
        self.dsp(dsp)?
            .one_as(
                "SELECT * FROM automations_runs WHERE id=? AND automation_id=?",
                [id, automation],
            )?
            .ok_or_else(|| Error::new("not_found", 404))
    }
    fn automation_runs(&self, dsp: &str, automation: &str, most: usize) -> Result<Vec<Run>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM automations_runs WHERE automation_id=? ORDER BY day DESC LIMIT ?",
            params![automation, most as i64],
        )
    }
    fn latest_automation_runs(&self, dsp: &str) -> Result<Vec<Run>> {
        self.dsp(dsp)?.query_as(
            "SELECT r.* FROM automations_runs r WHERE r.day=\
             (SELECT max(l.day) FROM automations_runs l WHERE l.automation_id=r.automation_id)",
            [],
        )
    }
    fn reading_automation_runs(&self, dsp: &str) -> Result<Vec<Run>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM automations_runs WHERE status=? ORDER BY started_at,id",
            [READING],
        )
    }
    fn start_automation_run(&self, dsp: &str, automation: &str, day: &str, at: i64) -> Result<Run> {
        let run = Run {
            id: crypto::id("run")?,
            automation_id: automation.to_owned(),
            manual_by: None,
            day: day.to_owned(),
            status: READING.to_owned(),
            reason: None,
            started_at: at,
        };
        self.dsp(dsp)?.exec(
            "INSERT INTO automations_runs (id,automation_id,day,status,started_at) \
             VALUES (?,?,?,?,?)",
            params![run.id, run.automation_id, run.day, run.status, at],
        )?;
        Ok(run)
    }
    fn finish_automation_run(
        &self,
        dsp: &str,
        id: &str,
        status: &str,
        reason: Option<&str>,
        at: i64,
    ) -> Result<()> {
        self.dsp(dsp)?.exec(
            "UPDATE automations_runs SET status=?,reason=?,finished_at=? WHERE id=?",
            params![status, reason, at, id],
        )?;
        Ok(())
    }
    fn add_automation_text(&self, dsp: &str, text: &Text) -> Result<()> {
        self.dsp(dsp)?.exec(
            "INSERT INTO automations_texts (key,run_id,name,body,left_out,channel) VALUES (?,?,?,?,?,?)",
            params![text.key, text.run_id, text.name, text.body, text.left_out, text.channel],
        )?;
        Ok(())
    }
    fn automation_texts(&self, dsp: &str, run: &str) -> Result<Vec<Text>> {
        self.dsp(dsp)?.query_as(
            "SELECT * FROM automations_texts WHERE run_id=? ORDER BY rowid",
            [run],
        )
    }
    fn automation_asks(&self, dsp: &str, run: &str) -> Result<Vec<Ask>> {
        self.dsp(dsp)?.query_as(
            "SELECT key,left_out IS NOT NULL AS left_out FROM automations_texts \
             WHERE run_id=? ORDER BY rowid",
            [run],
        )
    }
}
