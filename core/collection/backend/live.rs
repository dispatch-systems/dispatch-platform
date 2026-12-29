//! Validated, temporary driver results. Complete publications remain authoritative
//! for history; failed/cancelled/replaced attempts never overwrite them. Each collector
//! stages its own items; this is the store they are staged in and read from.
use crate::{
    Result,
    collection::registry::Provider,
    db::{self, Db, Store, s},
};
use jiff::ToSpan;
use rusqlite::params;
use serde_json::Value;
use std::{collections::BTreeMap, sync::Arc};

pub type LiveResults = Vec<(Arc<Value>, Vec<Value>)>;

#[derive(Default)]
pub struct LiveDay {
    pub runs: LiveResults,
    /// Any guarded run has staged an item for this day, even outside the selection.
    pub available: bool,
}

// No collection survives a restart, so neither do its live rows.
pub fn reset(db: &Db) -> Result<()> {
    db.exec("DELETE FROM collection_live_runs", [])?;
    Ok(())
}
impl Store {
    pub fn start_live(&self, job: &str, owner: &str, metadata: &Value) -> Result<()> {
        let dsp = self.guard(job, owner)?;
        let row = self.job_row(job, None)?;
        let db = self.collector(&dsp.id, row.provider())?;
        db.transaction(|| {
            // Each provider has one running collection per DSP. Discard any old attempt.
            db.exec("DELETE FROM collection_live_runs", [])?;
            db.exec(
                "INSERT INTO collection_live_runs VALUES (?,?,?)",
                params![job, owner, metadata.to_string()],
            )?;
            Ok(())
        })
    }
    /// Reads each guarded live run once for a date range. Covered days retain
    /// their metadata even before their first item has been staged.
    pub fn live_results_range(
        &self,
        dsp: &str,
        provider: Provider,
        from: &str,
        to: &str,
    ) -> Result<BTreeMap<String, LiveResults>> {
        Ok(self
            .live_days(dsp, provider, from, to, None)?
            .into_iter()
            .map(|(date, day)| (date, day.runs))
            .collect())
    }
    /// Selects items by key, keeping every covered run's metadata. None reads all items.
    pub fn live_days(
        &self,
        dsp: &str,
        provider: Provider,
        from: &str,
        to: &str,
        keys: Option<&[String]>,
    ) -> Result<BTreeMap<String, LiveDay>> {
        let parse = |date: &str| crate::foundation::clock::date(date);
        let start = parse(from)?;
        let end = parse(to)?;
        let db = self.collector(dsp, provider)?;
        let mut out: BTreeMap<String, LiveDay> = BTreeMap::new();
        for (job, owner) in self.jobs.query_as::<(String, String)>(
            "SELECT id,lease_owner FROM jobs WHERE dsp_id=? AND kind=? \
            AND status='running' AND lease_until>?",
            params![dsp, provider.job_kind(), db::now()],
        )? {
            // Includes current connection revision, actor permissions and lease ownership.
            if self.guard(&job, &owner).is_err() {
                continue;
            }
            if let Some(run) = run_metadata(&db, &job, &owner)? {
                let metadata: Value = serde_json::from_str(&run)?;
                if to < s(&metadata, "from") || from > s(&metadata, "to") {
                    continue;
                }
                let days: Vec<_> = start
                    .series(1.day())
                    .take_while(|day| *day <= end)
                    .map(|day| day.to_string())
                    .filter(|day| {
                        day.as_str() >= s(&metadata, "from") && day.as_str() <= s(&metadata, "to")
                    })
                    .collect();
                let mut items = run_items(&db, &job, from, to, &days, keys)?;
                let metadata = Arc::new(metadata);
                for date in days {
                    let rows = items.remove(&date);
                    let day = out.entry(date).or_default();
                    day.available |= rows.is_some();
                    day.runs.push((metadata.clone(), rows.unwrap_or_default()));
                }
            }
        }
        Ok(out)
    }
    pub fn clear_live(&self, dsp: &str, provider: Provider, job: Option<&str>) -> Result<()> {
        self.collector(dsp, provider)?.exec(
            "DELETE FROM collection_live_runs WHERE (?1 IS NULL OR job_id=?1)",
            [job],
        )?;
        Ok(())
    }
}

/// A date with staged items but no selected key gets an empty entry. Dates without
/// any items are absent. Both answers come from the same SQLite snapshot.
fn run_items(
    db: &Db,
    job: &str,
    from: &str,
    to: &str,
    days: &[String],
    keys: Option<&[String]>,
) -> Result<BTreeMap<String, Vec<Value>>> {
    let rows: Vec<(String, Option<String>)> = match keys {
        None => db.query_as(
            "SELECT date,data FROM collection_live_items WHERE job_id=? \
             AND date BETWEEN ? AND ? ORDER BY date,item_key",
            [job, from, to],
        )?,
        // Equalities on job and date let SQLite seek each item_key in the primary key.
        Some(keys) => db.query_as(
            "SELECT d.value,i.data FROM json_each(?2) d \
             LEFT JOIN collection_live_items i ON i.job_id=?1 AND i.date=d.value \
             AND i.item_key IN (SELECT value FROM json_each(?3)) \
             WHERE i.item_key IS NOT NULL OR EXISTS (SELECT 1 FROM collection_live_items \
             WHERE job_id=?1 AND date=d.value) ORDER BY d.value,i.item_key",
            params![
                job,
                serde_json::to_string(days)?,
                serde_json::to_string(keys)?
            ],
        )?,
    };
    let mut items: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for (date, data) in rows {
        let day = items.entry(date).or_default();
        if let Some(data) = data {
            day.push(serde_json::from_str(&data)?);
        }
    }
    Ok(items)
}

/// A live run's metadata, while the run is still `owner`'s.
pub fn run_metadata(db: &Db, job: &str, owner: &str) -> Result<Option<String>> {
    let run: Option<(String,)> = db.one_as(
        "SELECT metadata FROM collection_live_runs WHERE job_id=? AND owner=?",
        [job, owner],
    )?;
    Ok(run.map(|(metadata,)| metadata))
}
/// Sets one field of a live run's metadata, while the run is still `owner`'s.
pub fn set_run_field(db: &Db, job: &str, owner: &str, field: &str, value: &Value) -> Result<()> {
    db.exec(
        "UPDATE collection_live_runs SET metadata=json_set(metadata,?1,json(?2)) \
        WHERE job_id=?3 AND owner=?4",
        params![format!("$.{field}"), value.to_string(), job, owner],
    )?;
    Ok(())
}
/// Whether the job's live run holds `value` in one field of its metadata, such as a token
/// only the attempt that started it knows.
pub fn run_marked(db: &Db, job: &str, field: &str, value: &str) -> Result<bool> {
    Ok(db
        .one(
            "SELECT 1 FROM collection_live_runs WHERE job_id=? AND json_extract(metadata,?)=?",
            params![job, format!("$.{field}"), value],
        )?
        .is_some())
}

/// Stages one validated item of a live run, while the run is still `owner`'s. A later
/// item with the same key and date replaces it.
pub fn stage_item(
    db: &Db,
    job: &str,
    owner: &str,
    key: &str,
    date: &str,
    data: &str,
) -> Result<()> {
    db.exec(
        "INSERT OR REPLACE INTO collection_live_items SELECT job_id,?1,?2,?3 FROM \
        collection_live_runs WHERE job_id=?4 AND owner=?5",
        params![key, date, data, job, owner],
    )?;
    Ok(())
}
