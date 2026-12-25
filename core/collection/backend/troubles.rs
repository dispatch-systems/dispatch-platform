//! What is broken of a DSP's collecting: its connections, collections, their schedules and what
//! is read live, for the platform owner's list (`platform_owner::troubles`). A failure still to
//! be tried again isn't yet, and a connection that never worked isn't one that broke.
use super::{
    api::{
        jobs::{JobKind, JobStatus},
        types::ConnectionStatus,
    },
    readers,
    registry::Provider,
    schedules::Scheduled,
};
use crate::{
    Code, Result,
    accounts::api::types::Dsp,
    db::Store,
    job_statuses,
    manifest::{Trouble, registry},
    tenancy::catalog,
};

/// What a collection's trouble is known by, before its schedule's name. Diagnostics lists these
/// by their runs.
pub(crate) const COLLECTION: &str = "collection:";

/// The kinds of a DSP's jobs queued or under way.
const UNDERWAY: &str = concat!(
    "SELECT DISTINCT kind FROM jobs WHERE dsp_id=? \
     AND kind IN (SELECT value FROM json_each(?)) AND status IN ",
    job_statuses!(active)
);
const WORKED: &str = "SELECT 1 FROM jobs WHERE dsp_id=? \
    AND kind IN (SELECT value FROM json_each(?)) AND status='succeeded' LIMIT 1";

/// A provider's connection that has worked and is still on, as it stands.
struct Connected {
    provider: Provider,
    status: ConnectionStatus,
    error: Option<String>,
}

pub(crate) fn troubles(db: &Store, dsp: &Dsp, now: i64) -> Result<Vec<Trouble>> {
    let id = dsp.id.as_str();
    let features = db.features(id)?;
    let on = |name: &str| features.iter().any(|feature| feature == name);
    let mut found = Vec::new();
    let mut add = |id: String, words: String| found.push(Trouble { id, words });
    let connected = connected(db, id)?;
    for connection in &connected {
        let provider = connection.provider;
        let underway: Vec<(String,)> = db
            .jobs
            .query_as(UNDERWAY, [id, &JobKind::of([provider])?])?;
        if connection.status == ConnectionStatus::Error && underway.is_empty() {
            let needs_person = connection
                .error
                .as_deref()
                .is_some_and(|code| Code::text_is_any(code, Code::NEEDS_OWNER));
            let state = if needs_person {
                "needs verification"
            } else {
                "error"
            };
            let label = provider.collector().label();
            add(
                format!("connection:{}", provider.id()),
                format!("{label} {state}"),
            );
        }
        // Connecting again, or failing to, is the connection's to tell: what failed with it is
        // collected again once it's ready.
        let ready = connection.status == ConnectionStatus::Ready;
        for scheduled in Scheduled::all().filter(|s| s.provider() == provider) {
            let collection = scheduled.collection;
            let (kind, name, label) = (collection.job_kind, collection.schedule, collection.label);
            if !catalog::automation(kind).is_some_and(&on) {
                continue;
            }
            if ready
                && underway.iter().all(|(running,)| running != kind)
                && db
                    .last_run(id, kind)?
                    .is_some_and(|run| run.status == JobStatus::Failed)
            {
                add(format!("{COLLECTION}{name}"), format!("{label} failed"));
            }
            let schedule = if db.schedule_late(id, scheduled, now)? {
                "didn't run"
            } else if ready && db.schedule_left_off(id, scheduled)? {
                "is off"
            } else {
                continue;
            };
            let whose = if label.ends_with('s') { "'" } else { "'s" };
            add(
                format!("schedule:{name}"),
                format!("{label}{whose} schedule {schedule}"),
            );
        }
    }
    for (feature, reader) in registry().live_readers() {
        // What it reads from has worked, among the collectors its feature uses.
        let reads = Provider::all()
            .filter(|provider| feature.depends_on.contains(&provider.id()))
            .all(|provider| connected.iter().any(|c| c.provider == provider));
        if reads && readers::failing(db, dsp, feature, reader, now)? {
            add(
                format!("live:{}", reader.id()),
                format!("{} failing", reader.label()),
            );
        }
    }
    Ok(found)
}

/// The DSP's connections that are on and have worked: verified since their credentials were
/// saved, or by a run that succeeded before.
fn connected(db: &Store, dsp: &str) -> Result<Vec<Connected>> {
    let mut connected = Vec::new();
    for provider in Provider::all() {
        let connection: Option<(ConnectionStatus, Option<String>, bool)> =
            db.collector(dsp, provider)?.one_as(
                "SELECT status,error,verified_at IS NOT NULL FROM connections \
                 WHERE provider=? AND enabled=1",
                [provider.id()],
            )?;
        let Some((status, error, verified)) = connection else {
            continue;
        };
        if verified
            || db
                .jobs
                .one(WORKED, [dsp, &JobKind::of([provider])?])?
                .is_some()
        {
            connected.push(Connected {
                provider,
                status,
                error,
            });
        }
    }
    Ok(connected)
}
