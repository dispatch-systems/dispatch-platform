//! What is broken of a DSP's collecting: its connections, collections, their schedules and what
//! is read live, for the platform owner's list (`platform_owner::troubles`). A failure still to
//! be tried again isn't yet, and a connection that never worked isn't one that broke.
use super::{
    api::{
        jobs::{JobKind, JobStatus},
        types::ConnectionStatus,
    },
    readers::{self, Standing},
    registry::Provider,
    schedules::Scheduled,
};
use crate::{
    Code, Result,
    accounts::api::types::Dsp,
    db::{Store, millis},
    job_statuses,
    manifest::{Feature, Reads, Trouble, registry},
    tenancy::catalog,
};
use std::collections::HashSet;

/// What a collection's trouble is known by, before its schedule's name. Diagnostics lists these
/// by their runs.
pub(crate) const COLLECTION: &str = "collection:";

/// The kinds of a DSP's jobs queued or under way.
const UNDERWAY: &str = concat!(
    "SELECT DISTINCT kind FROM jobs INDEXED BY jobs_active WHERE dsp_id=? \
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
    updated_at: String,
}
impl Connected {
    fn failed_as(&self, codes: &[Code]) -> bool {
        self.error
            .as_deref()
            .is_some_and(|code| Code::text_is_any(code, codes))
    }
    /// Whether only a person can put it right: it needs its owner, or it refused what they
    /// entered, after which it waits before another try.
    fn refused(&self) -> bool {
        self.failed_as(Code::NEEDS_OWNER)
            || self.failed_as(Code::REJECTED_CREDENTIALS)
            || self.error.as_deref() == Some("attempt_cooldown")
    }
}

/// A feature's live reader, and how it stands for the DSP.
type Live = (&'static Feature, &'static dyn Reads, Standing);

/// What's broken at `now`, `listed` being the IDs of what was at the last look.
pub(crate) fn troubles(
    db: &Store,
    dsp: &Dsp,
    features: &[String],
    listed: &HashSet<String>,
    now: i64,
) -> Result<Vec<Trouble>> {
    let id = dsp.id.as_str();
    let on = |name: &str| features.iter().any(|feature| feature == name);
    let mut found = Vec::new();
    let mut add = |id: String, words: String| found.push(Trouble { id, words });
    let connected = connected(db, id, features)?;
    let live = registry()
        .live_readers()
        .map(|(feature, reader)| {
            let standing = readers::standing(db, dsp, reader, on(feature.switch.id), now)?;
            Ok((feature, reader, standing))
        })
        .collect::<Result<Vec<Live>>>()?;
    for connection in &connected {
        let provider = connection.provider;
        let underway: Vec<(String,)> = db
            .jobs
            .query_as(UNDERWAY, [id, &JobKind::of([provider])?])?;
        let failed = connection.status == ConnectionStatus::Error && underway.is_empty();
        let made_up = failed && read_live(db, id, connection, &live)?;
        let broken = failed && !made_up;
        if broken {
            // One that comes to need a person is told of, though its error was already.
            let (what, state) = if connection.failed_as(Code::NEEDS_OWNER) {
                ("verification", "needs verification")
            } else {
                ("connection", "error")
            };
            let label = provider.collector().label();
            add(
                format!("{what}:{}", provider.id()),
                format!("{label} {state}"),
            );
        }
        // Connecting again, or failing to, is the connection's to tell: what failed with it is
        // collected again once it works. What was listed before it signed in again stays.
        let works = connection.status == ConnectionStatus::Ready || made_up;
        for scheduled in Scheduled::all().filter(|s| s.provider() == provider) {
            let collection = scheduled.collection;
            let (kind, name, label) = (collection.job_kind, collection.schedule, collection.label);
            if !catalog::automation(kind).is_some_and(&on) {
                continue;
            }
            let active = underway.iter().any(|(running,)| running == kind);
            let trouble = format!("{COLLECTION}{name}");
            if (works || (!broken && listed.contains(&trouble)))
                && !active
                && db
                    .last_run(id, kind)?
                    .is_some_and(|run| run.status == JobStatus::Failed)
            {
                add(trouble, format!("{label} failed"));
            }
            if db.schedule_late(id, scheduled, active, now)? {
                let whose = if label.ends_with('s') { "'" } else { "'s" };
                add(
                    format!("schedule:{name}"),
                    format!("{label}{whose} schedule didn't run"),
                );
            }
        }
    }
    for (feature, reader, standing) in live {
        // What it reads from has worked, among the collectors its feature uses.
        let reads = Provider::all()
            .filter(|provider| feature.depends_on.contains(&provider.id()))
            .all(|provider| connected.iter().any(|c| c.provider == provider));
        if reads && standing == Standing::Failing {
            add(
                format!("live:{}", reader.id()),
                format!("{} failing", reader.label()),
            );
        }
    }
    Ok(found)
}

/// Whether a live reader makes up for `connection`'s failed sign-in: one that reads from it will
/// try again, or has kept a read since. Never for one only a person can put right.
fn read_live(db: &Store, dsp: &str, connection: &Connected, live: &[Live]) -> Result<bool> {
    if connection.refused() {
        return Ok(false);
    }
    let since = millis(&connection.updated_at).unwrap_or(i64::MAX);
    for (feature, reader, standing) in live {
        if feature.depends_on.contains(&connection.provider.id())
            && (*standing == Standing::Reading || db.kept_since(reader.id(), dsp, since)?)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The DSP's connections that are on, by their switch too, and have worked: verified since their
/// credentials were saved, or by a run that succeeded before.
fn connected(db: &Store, dsp: &str, features: &[String]) -> Result<Vec<Connected>> {
    let mut connected = Vec::new();
    let on = |provider: &Provider| features.iter().any(|feature| feature == provider.id());
    for provider in Provider::all().filter(on) {
        let connection: Option<(ConnectionStatus, Option<String>, String, bool)> =
            db.collector(dsp, provider)?.one_as(
                "SELECT status,error,updated_at,verified_at IS NOT NULL FROM connections \
                 WHERE provider=? AND enabled=1",
                [provider.id()],
            )?;
        let Some((status, error, updated_at, verified)) = connection else {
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
                updated_at,
            });
        }
    }
    Ok(connected)
}
