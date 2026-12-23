//! What a live read changes of the stops, tasks and addresses live route data holds, which are
//! nearly all of a day's rows. Most of a read's are as the last one left them, and asking so of
//! each as it's written held up the whole platform: they're compared ahead of that beside every
//! reader, so keeping the read writes only those it changes.
use super::{
    ADDRESS_COLUMNS, PreparedItinerary, STOP_COLUMNS, STOP_KEY, TASK_COLUMNS, TASK_KEY, Writes,
    address_row, list, shared_row, stop_row, task_row, tasks, widened_seen,
};
use dispatch_core::{Result, db::Db};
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
/// One itinerary's stops and tasks among them, by ID.
#[derive(Debug, Default)]
pub(in crate::backend) struct Changed {
    pub(in crate::backend) stops: HashSet<String>,
    pub(in crate::backend) tasks: HashSet<String>,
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
