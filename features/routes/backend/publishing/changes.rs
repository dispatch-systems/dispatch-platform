//! What a live read changes of the stops, tasks and addresses live route data holds, which are
//! nearly all of a day's rows. Most of a read's are as the last one left them, and asking so of
//! each as it's written held up the whole platform: they're compared ahead of that beside every
//! reader, so keeping the read writes only those it changes.
use super::{
    ADDRESS_COLUMNS, PreparedItinerary, STOP_COLUMNS, STOP_KEY, TASK_COLUMNS, TASK_KEY, Writes,
    address_row, list, shared_row, stop_row, task_row, tasks, widened_seen,
};
use dispatch_core::{Result, db::Db};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

/// The rows of a read that aren't held as it has them: new to live route data, or changed. A key
/// the read has twice is among them if either differs, so both are written in turn, as they'd be
/// without this. They hold only while live route data holds the read they were found against.
#[derive(Debug, Default)]
pub(in crate::backend) struct Changes {
    itineraries: HashMap<String, Changed>,
    /// The addresses' IDs, whichever itinerary sends them.
    pub(in crate::backend) addresses: HashSet<String>,
}
/// One itinerary's stops and tasks among them, by ID, and whether a stop or task held of it is
/// gone from the read.
#[derive(Debug, Default)]
pub(in crate::backend) struct Changed {
    pub(in crate::backend) stops: HashSet<String>,
    pub(in crate::backend) tasks: HashSet<String>,
    pub(in crate::backend) gone: bool,
}
impl Changes {
    /// An itinerary's, none if it wasn't compared.
    pub(in crate::backend) fn of(&self, itinerary: &str) -> Option<&Changed> {
        self.itineraries.get(itinerary)
    }
    /// Compares `itinerary` with the rows `publication` holds, and the addresses held beside them.
    pub(in crate::backend) fn compare(
        &mut self,
        db: &Db,
        publication: &str,
        day: &str,
        itinerary: &PreparedItinerary,
    ) -> Result<()> {
        let mut changed = Changed::default();
        let mut held =
            db.0.prepare_cached(&held("stops", STOP_KEY, STOP_COLUMNS))?;
        for stop in &itinerary.stops {
            if !stop_row(publication, day, itinerary, stop, |row| held.exists(row))? {
                changed.stops.insert(stop.id.clone());
            }
        }
        let mut held =
            db.0.prepare_cached(&self::held("tasks", TASK_KEY, TASK_COLUMNS))?;
        for (task, active) in tasks(itinerary) {
            let row = (task, active);
            if !task_row(publication, day, itinerary, row, |row| held.exists(row))? {
                changed.tasks.insert(task.id.clone());
            }
        }
        for gone in gone(itinerary)? {
            let held = format!("SELECT EXISTS(SELECT 1 {})", gone.from);
            changed.gone |= db.count(&held, params![publication, itinerary.id, gone.kept])? > 0;
        }
        self.itineraries.insert(itinerary.id.clone(), changed);
        let mut held = db.0.prepare_cached(&held_address())?;
        for (id, sent) in itinerary.addresses.iter().filter_map(address_row) {
            if !held.exists(shared_row(Writes::InPlace(None), "", day, sent))? {
                self.addresses.insert(id);
            }
        }
        Ok(())
    }
}

/// The rows of one table held of an itinerary that its read no longer has: `from` and what
/// follows it, asked of the publication, the itinerary and the IDs `kept`.
pub(in crate::backend) struct Gone {
    pub(in crate::backend) from: String,
    pub(in crate::backend) kept: String,
}
/// The stops and the tasks gone from `itinerary`.
pub(in crate::backend) fn gone(itinerary: &PreparedItinerary) -> Result<[Gone; 2]> {
    let of = |table, id, kept: Vec<&str>| -> Result<Gone> {
        Ok(Gone {
            from: format!(
                "FROM {table} WHERE publication_id=?1 AND itinerary_id=?2 \
                 AND {id} NOT IN (SELECT value FROM json_each(?3))"
            ),
            kept: serde_json::to_string(&kept)?,
        })
    };
    let stops = itinerary.stops.iter().map(|s| s.id.as_str());
    let tasks = tasks(itinerary).map(|(t, _)| t.id.as_str());
    Ok([
        of("stops", "stop_id", stops.collect())?,
        of("tasks", "task_id", tasks.collect())?,
    ])
}
/// Whether `table` holds a row that `statement` would leave unwritten in place, asked with the
/// values it's written with.
fn held(table: &str, key: &[&str], columns: &[&str]) -> String {
    let same = columns.iter().enumerate().map(|(n, column)| {
        let is = if key.contains(column) { "=" } else { "IS" };
        format!("{column} {is} ?{}", n + 1)
    });
    let same = same.collect::<Vec<_>>().join(" AND ");
    format!("SELECT 1 FROM {table} WHERE {same}")
}
/// Whether an address is held that `shared` would leave unwritten, asked so too: as it was sent,
/// and seen on the day already.
fn held_address() -> String {
    let columns = ADDRESS_COLUMNS.iter().copied();
    let columns: Vec<&str> = columns.chain(["first_seen_day", "last_seen_day"]).collect();
    let sent = (0..ADDRESS_COLUMNS.len()).map(|n| format!("?{}", n + 2));
    let first = ADDRESS_COLUMNS.len() + 2;
    let seen = widened_seen(
        "addresses",
        &format!("?{first}"),
        &format!("?{}", first + 1),
    );
    format!(
        "SELECT 1 FROM addresses WHERE address_id=?1 AND ({}) IS ({})",
        columns.join(","),
        list(sent.chain(seen)),
    )
}
