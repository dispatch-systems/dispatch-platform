//! How a live reader reads for a DSP, as Settings shows it with the section that sets when it
//! reads: its last read, when it reads next by the DSP's plan, as its task does, and its last
//! failure, from the records of the last two weeks.
use super::{now, plan};
use crate::{
    Error, Result,
    accounts::api::types::Dsp,
    collection::api::types::{LiveError, LiveRead, LiveReading},
    db::{self, Store},
    manifest::{Feature, Reads, registry},
};

/// How long a reader's reads fail, from the first to the newest, before it's failing: one alone is
/// still to be tried again.
const FAILING_MS: i64 = 30 * 60 * 1000;

/// How `reader` reads for `dsp` now: none while it reads nothing there, as while its feature is
/// off or its schedule isn't set. Refused for a reader no feature declares (`not_found`).
pub fn reading(db: &Store, dsp: &Dsp, reader: &str) -> Result<Option<LiveReading>> {
    let (feature, reads) = registry()
        .live_readers()
        .find(|(_, each)| each.id() == reader)
        .ok_or_else(|| Error::new("not_found", 404))?;
    let Some(plan) = plan(db, &dsp.id, &dsp.timezone, feature, reads)? else {
        return Ok(None);
    };
    let last = db.last_read(reader, &dsp.id)?;
    let ended = db.last_ended(reader, &dsp.id)?;
    // Its task's next slot is the first after its last read ended, in memory or started again.
    let after = last.as_ref().map_or(i64::MIN, |read| read.ended);
    Ok(Some(LiveReading {
        last_read: last.map(|read| LiveRead {
            at: db::at(read.at),
            kept: read.kept,
        }),
        next_read: db::at(plan.next_read(now(), after, ended)),
        last_error: db
            .last_failed(reader, &dsp.id)?
            .map(|(at, code)| LiveError {
                at: db::at(at),
                code,
            }),
    }))
}

/// How a reader stands for a DSP: whether it reads now, and gets anywhere.
#[derive(Clone, Copy, PartialEq)]
pub(in crate::collection) enum Standing {
    /// It reads nothing now, as outside its window.
    Resting,
    Reading,
    /// It reads, and its reads have failed for half an hour.
    Failing,
}

/// How `reader` stands for `dsp` at `now`.
pub(in crate::collection) fn standing(
    db: &Store,
    dsp: &Dsp,
    feature: &Feature,
    reader: &dyn Reads,
    now: i64,
) -> Result<Standing> {
    let Some(plan) = plan(db, &dsp.id, &dsp.timezone, feature, reader)? else {
        return Ok(Standing::Resting);
    };
    let ended = db.last_ended(reader.id(), &dsp.id)?;
    let open = plan.open_at(now);
    let Some(day) = open.filter(|day| ended.is_none_or(|last| last < day.date)) else {
        return Ok(Standing::Resting);
    };
    // What failed longer ago says nothing of now: it may have rested since, as while its
    // connection waited for a person.
    let since = day.open.max(now - 2 * FAILING_MS.max(plan.every()));
    let failed = db.failed_for(reader.id(), &dsp.id, since)?;
    Ok(if failed >= FAILING_MS {
        Standing::Failing
    } else {
        Standing::Reading
    })
}
