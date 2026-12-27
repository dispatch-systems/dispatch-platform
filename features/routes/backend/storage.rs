//! Routes storage registration and migrations, with one DSP store facade.
mod commands;
mod reads;
mod reprocess;

pub use reads::{LiveItinerary, LiveItineraryStop, LiveItineraryTask, live_stops};

pub(super) use commands::stage_prepared_routes_start;

use super::{maintenance, shaping::PreparedItinerary, staging::Staged};
use crate::api::types::{RouteDayView, RouteDays, RouteItineraryDetail, RouteReprocess};
use dispatch_core::{
    Result,
    accounts::Asker,
    collection::registry::AddedStorage,
    db::{
        Db, DspLease, Kind, Store,
        migrations::{add_column, widen_check},
    },
    ensure,
};
use dispatch_cortex::{
    self as cortex,
    routes::{Compressed, Mode},
};
use serde_json::{Value, json};

/// The route data database beside `cortex.sqlite`. It holds a day of tasks per
/// publication and answers day-range reads, so its indexes stay in memory.
pub const DATABASE: Kind = Kind::new("routedata", 1).cache(32768);
pub static STORAGE: AddedStorage = AddedStorage {
    id: "routedata",
    kind: DATABASE,
    marker: "storage.routedata",
    source: "routedata-v1",
    verify,
};
/// Live route data, beside historical route data: today alone, as its lists give it, in tables as
/// historical route data's.
pub const LIVE_DATABASE: Kind = Kind::new("routelive", 1).cache(8192);
pub static LIVE_STORAGE: AddedStorage = AddedStorage {
    id: "routelive",
    kind: LIVE_DATABASE,
    marker: "storage.routelive",
    source: "routelive-v1",
    verify: verify_live,
};
/// Migration 2: removed tasks join `tasks`, marked inactive; the itinerary keeps its
/// route-level lists; breaks and unknown stops get tables, and two views pre-join the
/// common questions.
pub(crate) fn add_details(db: &Db) -> Result<()> {
    add_column(db, "tasks", "active", "INTEGER NOT NULL DEFAULT 1")?;
    for column in ["rescue_actions", "sequence_edits", "pause_events"] {
        add_column(db, "itineraries", column, "TEXT")?;
    }
    db.0.execute_batch(include_str!("../migrations/routedata/0002_details.sql"))?;
    Ok(())
}
/// Migration 10: each itinerary keeps its work phone, found by the phone too.
pub(crate) fn add_work_phone(db: &Db) -> Result<()> {
    add_column(db, "itineraries", "work_phone", "TEXT")?;
    db.0.execute_batch(include_str!(
        "../migrations/routedata/0010_itinerary_work_phone.sql"
    ))?;
    Ok(())
}
/// Migration 13: a day may be marked as one without its delivered and picked-up task rows,
/// its itineraries' tasks then read from the responses kept whole in `route_raw`, which hold
/// every one. A day stored before this stays unmarked, and reads from its rows. With it, the
/// lookup that finds a package on a marked day, and an index no read used dropped.
pub(crate) fn add_old_days(db: &Db) -> Result<()> {
    add_column(
        db,
        "route_publications",
        "tasks_pruned",
        "INTEGER NOT NULL DEFAULT 0 CHECK (tasks_pruned IN (0, 1))",
    )?;
    db.0.execute_batch(include_str!("../migrations/routedata/0013_old_days.sql"))?;
    Ok(())
}
/// Migration 14: each driver's day keeps how many packages were taken off its route, counted here
/// from the rows of the days saved.
pub(crate) fn add_removed(db: &Db) -> Result<()> {
    add_column(db, "driver_days", "removed", "INTEGER")?;
    db.0.execute_batch(include_str!("../migrations/routedata/0014_removed.sql"))?;
    Ok(())
}
/// Migration 15: a day's responses may be stored as zstd packs them too, which the release after it
/// does. Their table is most of the database: widened in place.
pub(crate) fn add_zstd(db: &Db) -> Result<()> {
    widen_check(
        db,
        "route_raw",
        "CHECK(encoding='gzip')",
        "CHECK(encoding IN ('gzip','zstd'))",
    )
}
/// Live route data's migration 2: each itinerary keeps its work phone, as in historical route
/// data; a day's one read needs no index to find it by.
pub(crate) fn add_live_work_phone(db: &Db) -> Result<()> {
    add_column(db, "itineraries", "work_phone", "TEXT")
}
/// Live route data's migration 4: each driver's day has historical route data's `removed`, none
/// here, whichever release writes it.
pub(crate) fn add_live_removed(db: &Db) -> Result<()> {
    add_column(db, "driver_days", "removed", "INTEGER NOT NULL DEFAULT 0")
}
/// The tables both route databases read: missing once initialized, they fail closed, rather than
/// recreating lost data.
const READ_TABLES: [&str; 5] = [
    "route_publications",
    "routes",
    "itineraries",
    "drivers",
    "driver_days",
];
/// The tables of a publication's rows, all but its responses (`route_raw`). Rows a release before
/// wrote in others go as the upkeep trims a day (`maintenance`), or with the publication itself.
pub(super) const ROW_TABLES: [&str; 7] = [
    "tasks",
    "breaks",
    "unknown_stops",
    "staged_drivers",
    "driver_days",
    "itineraries",
    "routes",
];
fn verify(db: &Db) -> Result<()> {
    ensure(
        db.all("SELECT version FROM routedata_schema", [])? == vec![json!({"version":1})],
        "unsupported_routedata_schema",
        503,
    )?;
    verify_tables(db, &["tasks", "route_raw"])?;
    verify_live(db)
}
fn verify_live(db: &Db) -> Result<()> {
    verify_tables(db, &READ_TABLES)
}
fn verify_tables(db: &Db, tables: &[&str]) -> Result<()> {
    for table in tables {
        db.one(&format!("SELECT count(*) FROM {table} WHERE 0"), [])?;
    }
    Ok(())
}

/// What Routes reads and writes for a DSP: each day's routes, itineraries and packages, in
/// the database beside Cortex's, the collections that bring them and their expiry.
pub trait RoutesStore {
    /// Historical route data: the days kept.
    fn routes_db(&self, id: &str) -> Result<DspLease<'_>>;
    /// Live route data: today as the last whole live read left it.
    fn routes_live_db(&self, id: &str) -> Result<DspLease<'_>>;
    fn enqueue_routes(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        day: Option<&str>,
        mode: Mode,
        days: i64,
    ) -> Result<Value>;
    fn routes_schedule_ready(&self, id: &str) -> Result<()>;
    fn routes_jobs(&self, id: &str, mode: Mode) -> Result<Vec<(String, Value)>>;
    fn stage_routes_itineraries(
        &self,
        id: &str,
        staged: &Staged,
        itineraries: &[(PreparedItinerary, Compressed)],
    ) -> Result<()>;
    fn publish_routes(&self, id: &str, job: &str, staged: &Staged) -> Result<bool>;
    fn expire_routes(&self, id: &str) -> Result<usize>;
    /// One small step of removing what no reader sees: the rows only a release before kept of a
    /// day, and publications a newer one replaced, a retention window retired, or a job left
    /// unfinished. Answers whether more remains. A publication whose job still runs is being staged
    /// and is kept.
    fn sweep_routes(&self, id: &str) -> Result<bool>;
    fn reprocess_routes(&self, id: &str, day: Option<&str>) -> Result<RouteReprocess>;
    fn route_days(&self, id: &str) -> Result<RouteDays>;
    fn route_day(&self, id: &str, day: &str) -> Result<Option<RouteDayView>>;
    fn route_itinerary(
        &self,
        id: &str,
        day: &str,
        itinerary_id: &str,
    ) -> Result<Option<RouteItineraryDetail>>;
}
impl RoutesStore for Store {
    fn routes_db(&self, id: &str) -> Result<DspLease<'_>> {
        self.added_storage(id, cortex::PROVIDER, &STORAGE)
    }
    fn routes_live_db(&self, id: &str) -> Result<DspLease<'_>> {
        self.added_storage(id, cortex::PROVIDER, &LIVE_STORAGE)
    }
    fn enqueue_routes(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        day: Option<&str>,
        mode: Mode,
        days: i64,
    ) -> Result<Value> {
        commands::enqueue_routes(self, id, actor, key, day, mode, days)
    }
    fn routes_schedule_ready(&self, id: &str) -> Result<()> {
        commands::routes_schedule_ready(self, id)
    }
    fn routes_jobs(&self, id: &str, mode: Mode) -> Result<Vec<(String, Value)>> {
        commands::routes_jobs(self, id, mode)
    }
    fn stage_routes_itineraries(
        &self,
        id: &str,
        staged: &Staged,
        itineraries: &[(PreparedItinerary, Compressed)],
    ) -> Result<()> {
        commands::stage_routes_itineraries(self, id, staged, itineraries)
    }
    fn publish_routes(&self, id: &str, job: &str, staged: &Staged) -> Result<bool> {
        commands::publish_routes(self, id, job, staged)
    }
    fn expire_routes(&self, id: &str) -> Result<usize> {
        maintenance::expire_routes(self, id)
    }
    fn sweep_routes(&self, id: &str) -> Result<bool> {
        maintenance::sweep_routes_step(self, id, &mut None)
    }
    fn reprocess_routes(&self, id: &str, day: Option<&str>) -> Result<RouteReprocess> {
        reprocess::reprocess_routes(self, id, day)
    }
    fn route_days(&self, id: &str) -> Result<RouteDays> {
        reads::route_days(self, id)
    }
    fn route_day(&self, id: &str, day: &str) -> Result<Option<RouteDayView>> {
        reads::route_day(self, id, day)
    }
    fn route_itinerary(
        &self,
        id: &str,
        day: &str,
        itinerary_id: &str,
    ) -> Result<Option<RouteItineraryDetail>> {
        reads::route_itinerary(self, id, day, itinerary_id)
    }
}
