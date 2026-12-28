//! What the server keeps of each DSP's reading, in the environment's jobs database: each read's
//! outcome and time, with counts and codes only (`live_reads`), and the days each reader
//! started and stopped there (`live_days`), which a restart reads to go on as it was.
use crate::{Result, db::Store, manifest::Counts};
use jiff::civil::Date;
use rusqlite::params;
use serde_json::{Map, Value};

/// How long a DSP's reads and days are kept: three days, as a day may have thousands of reads.
const KEPT_FOR_MS: i64 = 3 * 24 * 60 * 60 * 1000;

/// One read, as its record keeps it.
pub(super) struct Read<'a> {
    pub reader: &'a str,
    pub dsp: &'a str,
    pub day: Date,
    /// When it began, once its turn came.
    pub at: i64,
    pub ms: i64,
    /// What it counted, kept; or why it wasn't, by its error's code.
    pub outcome: std::result::Result<Counts, String>,
}

/// A read as its record says it went: when it began and ended, and whether it was kept.
pub(super) struct LastRead {
    pub at: i64,
    /// Where its task's next slot is reckoned from: the first after it.
    pub ended: i64,
    pub kept: bool,
}

impl Store {
    /// How `reader` last read for the DSP, whatever came of it.
    pub(super) fn last_read(&self, reader: &str, dsp: &str) -> Result<Option<LastRead>> {
        let last: Option<(i64, i64, String)> = self.jobs.one_as(
            "SELECT at,ms,outcome FROM live_reads WHERE reader=? AND dsp_id=? \
             ORDER BY at DESC LIMIT 1",
            [reader, dsp],
        )?;
        Ok(last.map(|(at, ms, outcome)| LastRead {
            at,
            ended: at + ms,
            kept: outcome == "kept",
        }))
    }
    /// When `reader` last failed to read for the DSP, and its error's code.
    pub(super) fn last_failed(&self, reader: &str, dsp: &str) -> Result<Option<(i64, String)>> {
        self.jobs.one_as(
            "SELECT at,code FROM live_reads WHERE reader=? AND dsp_id=? AND outcome='failed' \
             ORDER BY at DESC LIMIT 1",
            [reader, dsp],
        )
    }
    /// When each read of `reader`'s for the DSP since `open` that failed began, the newest first:
    /// none from before the last it kept.
    pub(super) fn failed_reads(&self, reader: &str, dsp: &str, open: i64) -> Result<Vec<i64>> {
        let failed: Vec<(i64,)> = self.jobs.query_as(
            "SELECT at FROM live_reads WHERE reader=?1 AND dsp_id=?2 AND at>=?3 \
             AND at>COALESCE((SELECT max(at) FROM live_reads \
             WHERE reader=?1 AND dsp_id=?2 AND at>=?3 AND outcome='kept'),0) ORDER BY at DESC",
            params![reader, dsp, open],
        )?;
        Ok(failed.into_iter().map(|(at,)| at).collect())
    }
    /// Whether `reader` kept a read for the DSP that began after `since`.
    pub(in crate::collection) fn kept_since(
        &self,
        reader: &str,
        dsp: &str,
        since: i64,
    ) -> Result<bool> {
        let kept: Option<(i64,)> = self.jobs.one_as(
            "SELECT 1 FROM live_reads WHERE reader=? AND dsp_id=? AND at>? AND outcome='kept' \
             LIMIT 1",
            params![reader, dsp, since],
        )?;
        Ok(kept.is_some())
    }
    pub(super) fn record_read(&self, read: &Read) -> Result<()> {
        let (outcome, code, counts) = match &read.outcome {
            Ok(counts) => {
                let counts: Map<String, Value> = counts
                    .iter()
                    .map(|(name, count)| ((*name).to_owned(), Value::from(*count)))
                    .collect();
                ("kept", None, Some(Value::Object(counts).to_string()))
            }
            Err(code) => ("failed", Some(code.as_str()), None),
        };
        self.jobs.exec(
            "INSERT INTO live_reads(reader,dsp_id,day,at,ms,outcome,code,counts) \
             VALUES (?,?,?,?,?,?,?,?)",
            params![
                read.reader,
                read.dsp,
                read.day.to_string(),
                read.at,
                read.ms,
                outcome,
                code,
                counts
            ],
        )?;
        Ok(())
    }
    /// The days `reader` started for the DSP and hasn't stopped, earliest first.
    pub(super) fn unstopped_days(&self, reader: &str, dsp: &str) -> Result<Vec<Date>> {
        let days: Vec<(String,)> = self.jobs.query_as(
            "SELECT day FROM live_days WHERE reader=? AND dsp_id=? AND stopped_at IS NULL \
             ORDER BY day",
            [reader, dsp],
        )?;
        Ok(days
            .into_iter()
            .filter_map(|(day,)| day.parse().ok())
            .collect())
    }
    /// The last day `reader` ended for the DSP, its stop begun or done, if one is still
    /// recorded.
    pub(super) fn last_ended(&self, reader: &str, dsp: &str) -> Result<Option<Date>> {
        let day: Option<(Option<String>,)> = self.jobs.one_as(
            "SELECT max(day) FROM live_days WHERE reader=? AND dsp_id=? \
             AND (stopping_at IS NOT NULL OR stopped_at IS NOT NULL)",
            [reader, dsp],
        )?;
        Ok(day.and_then(|(day,)| day?.parse().ok()))
    }
    /// When the DSP's reader started the day and, if it ended, when the stop began. The
    /// latter survives an interrupted hook. Earlier records may have only the completion time.
    pub fn reader_day_times(
        &self,
        reader: &str,
        dsp: &str,
        day: &str,
    ) -> Result<Option<(i64, Option<i64>)>> {
        self.jobs.one_as(
            "SELECT started_at,coalesce(stopping_at,stopped_at) FROM live_days \
             WHERE reader=? AND dsp_id=? AND day=?",
            [reader, dsp, day],
        )
    }
    /// Whether `reader` started `day` for the DSP, stopped since or not.
    pub(super) fn day_started(&self, reader: &str, dsp: &str, day: Date) -> Result<bool> {
        Ok(self
            .jobs
            .one_as::<(i64,)>(
                "SELECT 1 FROM live_days WHERE reader=? AND dsp_id=? AND day=?",
                params![reader, dsp, day.to_string()],
            )?
            .is_some())
    }
    /// Records that `day` reads for the DSP: started now, unless it started already. A day
    /// whose stop began never reads again (`Plan::step`).
    pub(super) fn keep_day(&self, reader: &str, dsp: &str, day: Date, at: i64) -> Result<()> {
        self.jobs.exec(
            "INSERT INTO live_days(reader,dsp_id,day,started_at) VALUES (?,?,?,?) \
             ON CONFLICT(reader,dsp_id,day) DO NOTHING",
            params![reader, dsp, day.to_string(), at],
        )?;
        Ok(())
    }
    /// Records that `day`'s stop began for the DSP, when it first did: from then it reads no
    /// more, and its stop is asked again until it's done.
    pub(super) fn begin_stop(&self, reader: &str, dsp: &str, day: Date, at: i64) -> Result<()> {
        self.jobs.exec(
            "UPDATE live_days SET stopping_at=? WHERE reader=? AND dsp_id=? AND day=? \
             AND stopping_at IS NULL",
            params![at, reader, dsp, day.to_string()],
        )?;
        Ok(())
    }
    /// Records that `day` stopped for the DSP.
    pub(super) fn stop_day(&self, reader: &str, dsp: &str, day: Date, at: i64) -> Result<()> {
        self.jobs.exec(
            "UPDATE live_days SET stopped_at=? WHERE reader=? AND dsp_id=? AND day=?",
            params![at, reader, dsp, day.to_string()],
        )?;
        Ok(())
    }
    /// Lets every read and day of the DSP go, of every reader, as it's deleted.
    pub(crate) fn forget_reads(&self, dsp: &str) -> Result<()> {
        self.jobs
            .exec("DELETE FROM live_reads WHERE dsp_id=?", [dsp])?;
        self.jobs
            .exec("DELETE FROM live_days WHERE dsp_id=?", [dsp])?;
        Ok(())
    }
    /// Lets the DSP's reads from before the last three days go, and the days that stopped
    /// before then, whether any read was kept since or none.
    pub(super) fn prune_reads(&self, reader: &str, dsp: &str, at: i64) -> Result<()> {
        let before = at - KEPT_FOR_MS;
        self.jobs.transaction(|| {
            self.jobs.exec(
                "DELETE FROM live_reads WHERE reader=? AND dsp_id=? AND at<?",
                params![reader, dsp, before],
            )?;
            self.jobs.exec(
                "DELETE FROM live_days WHERE reader=? AND dsp_id=? AND stopped_at<?",
                params![reader, dsp, before],
            )?;
            Ok(())
        })
    }
}
