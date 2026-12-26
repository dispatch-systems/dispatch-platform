//! Job history, active-job lookups and batched public projections.
use crate::{
    Error, Result,
    accounts::api::types::Dsp,
    collection::api::jobs::{JobKind, JobRow, PublicJob},
    db::Store,
    job_statuses,
};
use rusqlite::{params, types::Value};
use std::collections::HashMap;

// Each query that reads, counts or runs a job takes `JobKind::known()`, so that none
// reaches a job of a kind this release doesn't run.
//
// The newest jobs of all DSPs, and of each active DSP and kind the last to succeed or fail, so
// that it doesn't drop out as others collect.
const RECENT: &str = "SELECT * FROM jobs WHERE id IN ( \
        SELECT id FROM (SELECT id FROM jobs WHERE kind IN (SELECT value FROM json_each(?1)) \
            ORDER BY created_at DESC LIMIT 200) \
        UNION SELECT (SELECT id FROM jobs WHERE dsp_id=dsps.value AND kind=kinds.value \
            AND status IN ('succeeded','failed') ORDER BY completed_at DESC LIMIT 1) \
            FROM json_each(?2) AS dsps, json_each(?1) AS kinds) \
    ORDER BY created_at DESC";
const RECENT_OF_KIND: &str =
    "SELECT * FROM jobs WHERE dsp_id=? AND kind=? ORDER BY created_at DESC LIMIT 200";
const RECENT_IN: &str = "SELECT * FROM jobs WHERE dsp_id=? \
    AND kind IN (SELECT value FROM json_each(?)) ORDER BY created_at DESC LIMIT 200";
const DSP_NAMES: &str = "SELECT id,name FROM dsps WHERE id IN (SELECT value FROM json_each(?))";
const METRICS: &str = "SELECT job_id,metrics FROM job_metrics \
    WHERE job_id IN (SELECT value FROM json_each(?)) ORDER BY attempt";
// A key that begins with `?2`, as a range the index of a DSP's keys answers: from the prefix
// up to `?3`, where `keys_end` says its keys end.
const KEYED: &str = "idempotency_key>=?2 AND idempotency_key<?3";
const JOB: &str = "SELECT * FROM jobs WHERE id=? AND (? IS NULL OR dsp_id=?) \
    AND kind IN (SELECT value FROM json_each(?))";
const ACTIVE_OF_KIND: &str = concat!(
    "SELECT * FROM jobs WHERE dsp_id=? AND kind=? AND status IN ",
    job_statuses!(active),
    " ORDER BY created_at DESC LIMIT 1"
);

/// Where the keys that begin with `prefix` end, in the order SQLite keeps text: the prefix
/// with its last character stepped to the next one, dropping any that has none. A prefix
/// nothing follows ends at a blob, which every text sorts before.
fn keys_end(prefix: &str) -> Value {
    let mut end: Vec<char> = prefix.chars().collect();
    while let Some(last) = end.pop() {
        if let Some(next) = (last..=char::MAX).nth(1) {
            end.push(next);
            return Value::Text(end.into_iter().collect());
        }
    }
    Value::Blob(Vec::new())
}

impl Store {
    pub fn public_job(&self, row: JobRow) -> Result<PublicJob> {
        let name = self.find_dsp(&row.dsp_id)?.name;
        let metrics = self.metrics(&row.id)?;
        PublicJob::new(row, name, metrics)
    }
    /// The recent jobs of a DSP, or of them all with each active DSP's last outcome of each kind.
    pub fn recent_jobs(&self, id: Option<&str>) -> Result<Vec<PublicJob>> {
        let known = JobKind::known()?;
        let rows: Vec<JobRow> = match id {
            Some(id) => self.jobs.query_as(RECENT_IN, [id, &known])?,
            None => {
                let dsps: Vec<(String,)> = self
                    .platform
                    .query_as("SELECT id FROM dsps WHERE status='active'", [])?;
                let dsps: Vec<String> = dsps.into_iter().map(|(dsp,)| dsp).collect();
                self.jobs
                    .query_as(RECENT, [known, serde_json::to_string(&dsps)?])?
            }
        };
        self.public_jobs(rows)
    }
    /// A DSP's recent jobs of one kind, however many of other kinds came since.
    pub fn recent_jobs_of(&self, id: &str, kind: &str) -> Result<Vec<PublicJob>> {
        self.public_jobs(self.jobs.query_as(RECENT_OF_KIND, [id, kind])?)
    }
    /// A DSP's recent jobs of these kinds, however many of others came since.
    pub fn recent_jobs_in(&self, id: &str, kinds: &[&str]) -> Result<Vec<PublicJob>> {
        let kinds = serde_json::to_string(kinds)?;
        self.public_jobs(self.jobs.query_as(RECENT_IN, [id, kinds.as_str()])?)
    }
    /// A DSP's latest unfinished job of a kind.
    pub fn active_job_of(&self, id: &str, kind: &str) -> Result<Option<JobRow>> {
        self.jobs.one_as(ACTIVE_OF_KIND, params![id, kind])
    }
    /// The ids of a DSP's unfinished jobs of a kind.
    pub fn active_job_ids(&self, id: &str, kind: &str) -> Result<Vec<String>> {
        let jobs: Vec<(String,)> = self.jobs.query_as(
            concat!(
                "SELECT id FROM jobs WHERE dsp_id=? AND kind=? AND status IN ",
                job_statuses!(active)
            ),
            params![id, kind],
        )?;
        Ok(jobs.into_iter().map(|(job,)| job).collect())
    }
    /// Whether a DSP has an unfinished job of any of these kinds.
    pub fn any_active_job(&self, id: &str, kinds: &[&str]) -> Result<bool> {
        let kinds = serde_json::to_string(kinds)?;
        Ok(self
            .jobs
            .one(
                concat!(
                    "SELECT 1 FROM jobs WHERE dsp_id=? AND kind IN ",
                    "(SELECT value FROM json_each(?)) AND status IN ",
                    job_statuses!(active),
                    " LIMIT 1"
                ),
                [id, kinds.as_str()],
            )?
            .is_some())
    }
    /// A DSP's latest job of a kind that collects `date`, or that names no date at all.
    pub fn latest_job_for_date(&self, id: &str, kind: &str, date: &str) -> Result<Option<JobRow>> {
        self.jobs.one_as(
            "SELECT * FROM jobs WHERE dsp_id=? AND kind=? \
            AND (json_extract(request,'$.date')=? OR request='{}') ORDER BY created_at DESC LIMIT 1",
            params![id, kind, date],
        )
    }
    /// A DSP's latest job of a kind that collects everyone's days from `first` to `last`: one that
    /// names any of them, or them all, or that names none and ran from the instant `from` up to
    /// `until`.
    pub fn latest_job_for_days(
        &self,
        id: &str,
        kind: &str,
        (first, last): (&str, &str),
        (from, until): (&str, &str),
    ) -> Result<Option<JobRow>> {
        self.jobs.one_as(
            "SELECT * FROM jobs WHERE dsp_id=?1 AND kind=?2 \
            AND (json_extract(request,'$.date') BETWEEN ?3 AND ?4 \
            OR (json_extract(request,'$.allEmployees')=1 \
            AND json_extract(request,'$.from')=?3 AND json_extract(request,'$.to')=?4) \
            OR (request='{}' AND COALESCE(started_at,created_at)>=?5 \
            AND COALESCE(started_at,created_at)<?6)) ORDER BY created_at DESC LIMIT 1",
            params![id, kind, first, last, from, until],
        )
    }
    /// A DSP's latest job of a kind whose request holds each of these fields' values.
    pub fn latest_job_requesting(
        &self,
        id: &str,
        kind: &str,
        fields: &[(&'static str, &str)],
    ) -> Result<Option<JobRow>> {
        let mut sql = "SELECT * FROM jobs WHERE dsp_id=? AND kind=?".to_owned();
        for (field, _) in fields {
            // Field names are the code's own, never a caller's input.
            debug_assert!(
                field
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            );
            sql.push_str(&format!(" AND json_extract(request,'$.{field}')=?"));
        }
        sql.push_str(" ORDER BY created_at DESC,rowid DESC LIMIT 1");
        let values = [id, kind]
            .into_iter()
            .chain(fields.iter().map(|(_, value)| *value));
        self.jobs.one_as(&sql, rusqlite::params_from_iter(values))
    }
    /// Whether a DSP has any key beginning with `prefix`. Even a finished job or one of
    /// a kind this release doesn't know means its schedule already queued that run.
    pub(in crate::collection) fn any_job_keyed(&self, id: &str, prefix: &str) -> Result<bool> {
        Ok(self
            .jobs
            .one_as::<(i64,)>(
                &format!("SELECT 1 FROM jobs WHERE dsp_id=?1 AND {KEYED} LIMIT 1"),
                params![id, prefix, keys_end(prefix)],
            )?
            .is_some())
    }
    /// The jobs a DSP queued under keys that begin with `prefix`, as one request queues a
    /// batch: those of the `first` kind first, then by key.
    pub fn jobs_keyed(&self, id: &str, prefix: &str, first: &str) -> Result<Vec<JobRow>> {
        self.jobs.query_as(
            &format!(
                "SELECT * FROM jobs WHERE dsp_id=?1 AND {KEYED} \
                 AND kind IN (SELECT value FROM json_each(?4)) \
                 ORDER BY CASE kind WHEN ?5 THEN 0 ELSE 1 END,idempotency_key"
            ),
            params![id, prefix, keys_end(prefix), JobKind::known()?, first],
        )
    }
    /// A DSP's latest job of a kind queued under a key that begins with `prefix` that
    /// failed, or else was cancelled.
    pub fn stopped_job_keyed(&self, id: &str, kind: &str, prefix: &str) -> Result<Option<JobRow>> {
        self.jobs.one_as(
            &format!(
                "SELECT * FROM jobs WHERE dsp_id=?1 AND {KEYED} AND kind=?4 \
                 AND status IN ('failed','cancelled') \
                 ORDER BY CASE status WHEN 'failed' THEN 0 ELSE 1 END,created_at DESC LIMIT 1"
            ),
            params![id, prefix, keys_end(prefix), kind],
        )
    }
    /// Jobs as the API answers them, read together: their DSPs' names and their metrics once
    /// for them all.
    pub fn public_jobs(&self, rows: Vec<JobRow>) -> Result<Vec<PublicJob>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let dsps = serde_json::to_string(&rows.iter().map(|r| &r.dsp_id).collect::<Vec<_>>())?;
        let names: HashMap<String, String> = self
            .platform
            .query_as::<(String, String)>(DSP_NAMES, [dsps])?
            .into_iter()
            .collect();
        self.project_jobs(rows, |id| {
            names
                .get(id)
                .cloned()
                .ok_or_else(|| Error::new("dsp_not_found", 404))
        })
    }
    /// Reuse a DSP read under the same transition lock when every job belongs to it.
    pub fn public_jobs_for_dsp(&self, dsp: &Dsp, rows: Vec<JobRow>) -> Result<Vec<PublicJob>> {
        if rows.is_empty() || rows.iter().any(|row| row.dsp_id != dsp.id) {
            return self.public_jobs(rows);
        }
        self.project_jobs(rows, |_| Ok(dsp.name.clone()))
    }
    fn project_jobs(
        &self,
        rows: Vec<JobRow>,
        name: impl Fn(&str) -> Result<String>,
    ) -> Result<Vec<PublicJob>> {
        let ids = serde_json::to_string(&rows.iter().map(|r| &r.id).collect::<Vec<_>>())?;
        let mut metrics: HashMap<String, Vec<crate::collection::api::metrics::JobMetrics>> =
            HashMap::new();
        for (job, stored) in self.jobs.query_as::<(String, String)>(METRICS, [ids])? {
            metrics
                .entry(job)
                .or_default()
                .push(serde_json::from_str(&stored)?);
        }
        rows.into_iter()
            .map(|row| {
                let name = name(&row.dsp_id)?;
                let metrics = metrics.remove(&row.id).unwrap_or_default();
                PublicJob::new(row, name, metrics)
            })
            .collect()
    }
    pub fn job_row(&self, id: &str, dsp: Option<&str>) -> Result<JobRow> {
        self.jobs
            .one_as(JOB, params![id, dsp, dsp, JobKind::known()?])?
            .ok_or_else(|| Error::new("job_not_found", 404))
    }
}
