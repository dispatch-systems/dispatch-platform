//! The rule for a read that lost rows, shared by the collections that keep the performance
//! API's reads.
use dispatch_core::db::at;
use serde::Serialize;
use std::collections::HashMap;

/// How long before a held read another must confirm what it saw; a dataset gone empty, as
/// it reads while Cortex answers nothing, waits longer.
const CONFIRM_AFTER_MS: i64 = 30 * 60_000;
const CONFIRM_EMPTY_AFTER_MS: i64 = 12 * 3_600_000;

/// A read a feature stored: when it was collected, and each dataset's rows.
pub struct StoredRead {
    pub collected_at: String,
    pub rows: HashMap<String, i64>,
}

/// A dataset that answered with fewer rows than the published read has.
#[derive(Debug, Serialize)]
pub struct Shrunk<'a> {
    pub dataset: &'a str,
    pub rows: i64,
    pub published: i64,
}

/// The datasets that answered with fewer rows than were published, as they do while Cortex
/// republishes them; `captured` is each dataset's rows as just read. A read with any is held
/// rather than published, until `confirmed`.
pub fn shrunk<'a>(
    published: &StoredRead,
    captured: impl Iterator<Item = (&'a str, usize)>,
) -> Vec<Shrunk<'a>> {
    captured
        .filter_map(|(dataset, rows)| {
            let (rows, published) = (rows as i64, *published.rows.get(dataset)?);
            (rows < published).then_some(Shrunk {
                dataset,
                rows,
                published,
            })
        })
        .collect()
}

/// Whether `held`, the reads held since the published one, confirm what shrank: one at least
/// half an hour before `now`, or twelve hours for a dataset gone empty, saw the same counts
/// for those datasets. A drop seen twice that far apart is what Amazon now has.
pub fn confirmed(shrunk: &[Shrunk<'_>], held: &[StoredRead], now: i64) -> bool {
    let wait = if shrunk.iter().any(|dataset| dataset.rows == 0) {
        CONFIRM_EMPTY_AFTER_MS
    } else {
        CONFIRM_AFTER_MS
    };
    let by = at(now - wait);
    held.iter().any(|read| {
        read.collected_at <= by
            && (shrunk.iter()).all(|dataset| read.rows.get(dataset.dataset) == Some(&dataset.rows))
    })
}
