//! What a collection from Paycom's pages and one through its API both do around their reading:
//! ask what is already kept, and bring what was read together as one workforce.
use super::{JOB_KIND, collect::source_url};
use dispatch_core::{
    Error, Result,
    collection::browser::Run,
    db::{self, s},
    manifest::registry,
};
use serde_json::{Value, json};

/// What the feature that keeps timecards already holds for the job's DSP, asked only while the
/// job is still this worker's.
pub(crate) async fn kept(run: &Run<'_>, question: Value) -> Result<Value> {
    let (job, owner) = (run.job.to_owned(), run.owner.to_owned());
    run.state
        .read(move |store| {
            let dsp = store.guard(&job, &owner)?;
            registry().keeper(JOB_KIND).kept(store, &dsp.id, &question)
        })
        .await
}
/// The employees it holds, as it answers `question` with a list of them.
pub(crate) async fn kept_employees(run: &Run<'_>, question: Value) -> Result<Vec<Value>> {
    match kept(run, question).await? {
        Value::Array(employees) => Ok(employees),
        _ => Err(Error::new("invalid_workforce", 502)),
    }
}

/// The employees and cards read for `period`, a provider's period, each employee with the link
/// to their timecard at `site`. They count as collected at `since`, before the first was read: a
/// punch made after it may be missing.
pub(super) fn workforce(
    site: &str,
    period: &Value,
    since: i64,
    employees: Vec<Value>,
    timecards: Vec<Value>,
) -> Value {
    let sources = employees
        .iter()
        .map(|employee| {
            json!({"employeeCode":employee["code"],"periodKey":period["key"],
                "url":source_url(site, employee, period)})
        })
        .collect::<Vec<_>>();
    json!({"employees":employees,"timecards":timecards,"sources":sources,
        "from":s(period, "start"),"to":s(period, "end"),"collectedAt":db::at(since)})
}
