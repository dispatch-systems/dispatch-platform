//! Writing a captured day into the database: its route list, each itinerary's rows as `rows`
//! flattens them, and every response whole, compressed; then making it the day's read. A day
//! being staged has its rows added under a publication of its own. Live route data's one day is
//! kept in place, read by read, and holds of each itinerary only its own rows, as its lists give
//! them.
//!
//! What only an itinerary's own view shows has no row: its stops, their addresses, and the packages
//! its driver delivered or picked up are read from its response (`reads::route_itinerary`), which
//! holds them compressed. The packages left undelivered are rows, which what other features read
//! of a day's drivers is made of; so are those taken off a route, for the release before to count
//! (`ops/rollback-storage.md`).
use super::{
    shaping::{ItineraryRows, PreparedItinerary, flag, integer, list_text, stamp, text},
    staging::Staged,
    work_phones::Stored,
};
use dispatch_core::{
    Error, Result,
    db::{Db, s},
    ensure,
};
use dispatch_cortex::routes::Lists;
use rusqlite::params;
use rusqlite::types::Value as SqlValue;
use serde_json::{Value, json};

/// How rows are written: added under a publication being staged; or kept in place in the one
/// publication live route data holds, where a row new to the read is inserted, one that changed
/// is updated, and one unchanged is left unwritten.
#[derive(Clone, Copy)]
pub(super) enum Writes {
    Staged,
    InPlace,
}

/// Makes a staged day its scope's read, in one transaction, if it was collected later than
/// the read the day has, in whatever order the two are published: the day's last read is
/// left inactive, each of the new one's itineraries that shows no work phone keeps the one last
/// stored for it, none if none, by the last read or by `live`, what live route data keeps of the
/// day (`work_phones`), and what the new one sent of the drivers the days share is written over
/// them. A day collected no later is left inactive itself, changing nothing a read shows. Either
/// way `sweep_routes` deletes what's inactive in small steps; only flags, the new read's kept
/// phones and its drivers change here, so the platform lock is held for moments. Answers whether
/// it is the day's read now. One with no itinerary, of a day either of those has some of, is a
/// lost read, refused (`routes_capture_invalid`).
pub(super) fn publish_day(db: &Db, job: &str, staged: &Staged, live: Stored) -> Result<bool> {
    db.transaction(|| {
        let row = db
            .one(
                "SELECT collected_at,itinerary_count,\
                 (SELECT count(*) FROM itineraries WHERE publication_id=p.id) stored \
                 FROM route_publications p WHERE id=? AND job_id=? AND active=0",
                [&staged.publication, job],
            )?
            .ok_or_else(|| Error::new("routes_capture_invalid", 502))?;
        ensure(
            row["itinerary_count"] == row["stored"] && row["stored"] == json!(staged.itineraries),
            "routes_capture_invalid",
            502,
        )?;
        let scope = "day=? AND station=? AND service_area_id=? AND provider=? AND active=1";
        let later = db.one(
            &format!("SELECT 1 FROM route_publications WHERE {scope} AND collected_at>=?"),
            params![
                staged.day,
                staged.station,
                staged.service_area_id,
                staged.provider,
                s(&row, "collected_at")
            ],
        )?;
        if later.is_some() {
            return Ok(false);
        }
        let in_scope = params![
            staged.day,
            staged.station,
            staged.service_area_id,
            staged.provider
        ];
        let mut stored = live;
        for replaced in db.all(
            &format!("SELECT id FROM route_publications WHERE {scope}"),
            in_scope,
        )? {
            stored = stored.with(Stored::of(db, s(&replaced, "id"))?);
        }
        ensure(
            staged.itineraries > 0 || stored.is_empty(),
            "routes_capture_invalid",
            502,
        )?;
        db.exec(
            &format!("UPDATE route_publications SET active=0 WHERE {scope}"),
            in_scope,
        )?;
        db.exec(
            "UPDATE route_publications SET active=1 WHERE id=?",
            [&staged.publication],
        )?;
        stored.keep_staged(db, &staged.publication)?;
        share(db, &staged.publication, &staged.day)?;
        Ok(true)
    })
}

const ROUTE_KEY: &[&str] = &["publication_id", "route_id"];
const ROUTE_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "route_id",
    "rms_route_id",
    "route_code",
    "company_id",
    "service_type",
    "route_status",
    "progress_status",
    "planned_departure_at",
    "created_at",
    "duration_secs",
    "total_stops",
    "total_tasks",
    "unassigned_stops",
    "unassigned_packages",
    "late_departing",
    "pre_dispatch",
    "same_day",
    "transporter_ids",
    "summary",
];
const ITINERARY_KEY: &[&str] = &["publication_id", "itinerary_id"];
const TASK_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "itinerary_id",
    "stop_id",
    "task_id",
    "transporter_id",
    "tracking_id",
    "order_id",
    "task_type",
    "task_state",
    "state_context",
    "execution_status",
    "address_id",
    "window_start_at",
    "window_end_at",
    "executed_at",
    "latitude",
    "longitude",
    "box_type",
    "weight",
    "weight_unit",
    "length",
    "width",
    "height",
    "volume_unit",
    "time_windowed",
    "high_value",
    "customer_return",
    "address_type",
    "events",
    "active",
];
const DAY_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "transporter_id",
    "itinerary_id",
    "route_code",
    "departed_at",
    "first_stop_at",
    "last_stop_at",
    "session_end_at",
    "stops_total",
    "stops_completed",
    "tasks_total",
    "delivered",
    "picked_up",
    "not_delivered",
    "removed",
    "breaks_secs",
    "overtime_secs",
];
const BREAK_KEY: &[&str] = &["publication_id", "itinerary_id", "planned", "ordinal"];
const BREAK_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "itinerary_id",
    "transporter_id",
    "ordinal",
    "planned",
    "break_id",
    "kind",
    "state",
    "sequence",
    "punch_id",
    "started_at",
    "ended_at",
    "planned_start_at",
    "planned_end_at",
    "min_duration_ms",
];
const UNKNOWN_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "itinerary_id",
    "transporter_id",
    "ordinal",
    "entered_at",
    "exited_at",
    "enter_latitude",
    "enter_longitude",
    "exit_latitude",
    "exit_longitude",
];
/// What a read sends of a driver, whose row the days share, beside the days they were seen.
const DRIVER_COLUMNS: &[&str] = &[
    "first_name",
    "last_name",
    "initials",
    "work_phone",
    "person_type",
    "company_id",
];
fn list(items: impl IntoIterator<Item = String>) -> String {
    items.into_iter().collect::<Vec<_>>().join(",")
}
/// The statement adding one row of `table`'s `columns`, as `insert` does.
fn added(insert: &str, table: &str, columns: &[&str]) -> String {
    let values = vec!["?"; columns.len()].join(",");
    format!(
        "{insert} INTO {table}({}) VALUES ({values})",
        columns.join(",")
    )
}
/// The statement writing one row of `table`'s `columns`: as `insert` adds it, staged; in place,
/// inserted when its `key` is new, and otherwise updated only where another column differs.
fn statement(write: Writes, insert: &str, table: &str, key: &[&str], columns: &[&str]) -> String {
    if matches!(write, Writes::Staged) {
        return added(insert, table, columns);
    }
    let rest: Vec<&str> = columns
        .iter()
        .copied()
        .filter(|c| !key.contains(c))
        .collect();
    format!(
        "{} ON CONFLICT({}) DO UPDATE SET {} WHERE ({}) IS NOT ({})",
        added("INSERT", table, columns),
        key.join(","),
        list(rest.iter().map(|c| format!("{c}=excluded.{c}"))),
        list(rest.iter().map(|c| format!("{table}.{c}"))),
        list(rest.iter().map(|c| format!("excluded.{c}"))),
    )
}
/// What writing a driver does over the row the days share: its `columns` written and the days they
/// were seen widened, only where that changes something.
fn shared_update(columns: &[&str]) -> String {
    let seen = ["first_seen_day", "last_seen_day"];
    let widened = widened_seen("excluded.first_seen_day", "excluded.last_seen_day");
    let set = columns
        .iter()
        .map(|c| format!("{c}=excluded.{c}"))
        .chain(seen.iter().zip(&widened).map(|(c, w)| format!("{c}={w}")));
    let now = columns.iter().chain(&seen).map(|c| format!("drivers.{c}"));
    let then = columns
        .iter()
        .map(|c| format!("excluded.{c}"))
        .chain(widened.iter().cloned());
    format!(
        "ON CONFLICT(transporter_id) DO UPDATE SET {} WHERE ({}) IS NOT ({})",
        list(set),
        list(now),
        list(then),
    )
}
/// Prospective seen values, shared by the upsert and the read-only live proof. Keep the
/// SQLite NULL/type/collation behavior in one place instead of approximating min/max in Rust.
pub(super) fn widened_seen(first: &str, last: &str) -> [String; 2] {
    [
        format!("min(drivers.first_seen_day,{first})"),
        format!("max(drivers.last_seen_day,{last})"),
    ]
}

/// The day's planned routes, as its newer list names them.
pub(super) fn planned_routes(lists: &Lists) -> &[Value] {
    let routes = lists.route_summaries["rmsRouteSummaries"].as_array();
    routes.map_or(&[], Vec::as_slice)
}
/// The key a planned route's row is stored under.
pub(super) fn route_id(route: &Value) -> String {
    text(&route["routeId"]).unwrap_or_else(|| text(&route["rmsRouteId"]).unwrap_or_default())
}
/// The day's planned routes, inside the caller's transaction. Answers the rows written.
pub(super) fn write_routes(
    db: &Db,
    write: Writes,
    publication: &str,
    day: &str,
    routes: &[Value],
) -> Result<usize> {
    let mut write_route = db.0.prepare_cached(&statement(
        write,
        "INSERT OR REPLACE",
        "routes",
        ROUTE_KEY,
        ROUTE_COLUMNS,
    ))?;
    let mut written = 0;
    for route in routes {
        let transporters: Vec<Value> = route["transporters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| t["transporterId"].as_str().map(|v| json!(v)))
            .collect();
        written += write_route.execute(params![
            publication,
            day,
            route_id(route),
            text(&route["rmsRouteId"]),
            text(&route["routeCode"]),
            text(&route["companyId"]),
            text(&route["serviceTypeName"]),
            text(&route["routeStatus"]),
            text(&route["progressStatus"]),
            stamp(&route["plannedDepartureTime"]),
            stamp(&route["routeCreationTime"]),
            integer(&route["routeDuration"]),
            integer(&route["totalStops"]),
            integer(&route["totalTasks"]),
            integer(&route["unassignedStops"]),
            integer(&route["unassignedPackages"]),
            flag(&route["lateDeparting"]),
            flag(&route["preDispatch"]),
            flag(&route["sameDayRoute"]),
            Value::Array(transporters).to_string(),
            // Nothing reads it, and the column takes no null.
            "{}"
        ])?;
    }
    Ok(written)
}

/// What a read sends of a driver, whose row the days share, by `columns` after their ID: their
/// names, written over the row's though null, then the rest. The live no-change proof reads the
/// names it writes. An itinerary's sends their phone and company too, an assigned route's neither.
pub(super) struct DriverWrite {
    pub id: String,
    pub first: Option<String>,
    pub last: Option<String>,
    columns: &'static [&'static str],
    rest: Vec<SqlValue>,
}
impl DriverWrite {
    pub(super) fn new(
        id: String,
        person: &Value,
        columns: &'static [&'static str],
        rest: Vec<SqlValue>,
    ) -> Self {
        Self {
            id,
            first: text(&person["firstName"]),
            last: text(&person["lastName"]),
            columns,
            rest,
        }
    }
    pub(super) fn itinerary(itinerary: &ItineraryRows) -> Option<Self> {
        let person = &itinerary.person;
        if person.is_null() {
            return None;
        }
        let company = itinerary
            .columns
            .iter()
            .find(|(c, _)| c == "company_id")
            .and_then(|(_, v)| v.as_str().map(str::to_owned));
        Some(Self::new(
            itinerary.transporter_id.clone(),
            person,
            DRIVER_COLUMNS,
            vec![
                text(&person["initials"]).into(),
                text(&person["workPhoneNumber"]).into(),
                list_text(&person["personType"]).into(),
                company.into(),
            ],
        ))
    }
    /// Their ID, then their `columns`' values.
    fn sent(self) -> impl Iterator<Item = SqlValue> {
        let names = [self.id.into(), self.first.into(), self.last.into()];
        names.into_iter().chain(self.rest)
    }
    /// Stages it under `publication` until `share`, inside the caller's transaction.
    fn stage(self, db: &Db, publication: &str) -> Result<()> {
        let columns: Vec<&str> = ["publication_id", "transporter_id"]
            .into_iter()
            .chain(self.columns.iter().copied())
            .collect();
        let sql = added("INSERT OR REPLACE", "staged_drivers", &columns);
        let row = std::iter::once(publication.to_owned().into()).chain(self.sent());
        db.0.prepare_cached(&sql)?
            .execute(rusqlite::params_from_iter(row))?;
        Ok(())
    }
    /// Writes it over the row the days share, as seen on `day` and as `share` does from staging,
    /// inside the caller's transaction. Answers the rows written.
    pub(super) fn keep(self, db: &Db, day: &str) -> Result<usize> {
        let columns: Vec<&str> = std::iter::once("transporter_id")
            .chain(self.columns.iter().copied())
            .chain(["first_seen_day", "last_seen_day"])
            .collect();
        let sql = format!(
            "{} {}",
            added("INSERT", "drivers", &columns),
            shared_update(self.columns),
        );
        let row = self
            .sent()
            .chain([day.to_owned().into(), day.to_owned().into()]);
        Ok(db
            .0
            .prepare_cached(&sql)?
            .execute(rusqlite::params_from_iter(row))?)
    }
}

/// A stored response, compressed, inside the caller's transaction.
pub(super) fn write_raw(
    db: &Db,
    publication: &str,
    name: &str,
    raw_bytes: usize,
    body: &[u8],
) -> Result<()> {
    db.0.prepare_cached(
        "INSERT INTO route_raw(publication_id,name,encoding,raw_bytes,body) \
         VALUES (?,?,'gzip',?,?)",
    )?
    .execute(params![publication, name, raw_bytes as i64, body])?;
    Ok(())
}
/// One itinerary's own rows under `publication`, inside the caller's transaction: what it sends of
/// its driver is written apart (`DriverWrite`). Answers the rows written.
pub(super) fn write_itinerary(
    db: &Db,
    write: Writes,
    publication: &str,
    day: &str,
    itinerary: &ItineraryRows,
) -> Result<usize> {
    let prepare = |table: &str, key: &[&str], columns: &[&str]| {
        db.0.prepare_cached(&statement(write, "INSERT", table, key, columns))
    };
    let mut columns = vec!["publication_id", "day", "itinerary_id"];
    columns.extend(itinerary.columns.iter().map(|(c, _)| c.as_str()));
    let mut bound: Vec<Value> = vec![json!(publication), json!(day), json!(itinerary.id)];
    bound.extend(itinerary.columns.iter().map(|(_, v)| v.clone()));
    let mut written = prepare("itineraries", ITINERARY_KEY, &columns)?
        .execute(rusqlite::params_from_iter(bound.iter().map(sql_value)))?;
    let d = &itinerary.day;
    written += prepare("driver_days", ITINERARY_KEY, DAY_COLUMNS)?.execute(params![
        publication,
        day,
        itinerary.transporter_id,
        itinerary.id,
        d.route_code,
        d.departed_at,
        d.first_stop_at,
        d.last_stop_at,
        d.session_end_at,
        d.stops_total,
        d.stops_completed,
        d.tasks_total,
        d.delivered,
        d.picked_up,
        d.not_delivered,
        d.removed,
        d.breaks_secs,
        d.overtime_secs
    ])?;
    let mut write_break = prepare("breaks", BREAK_KEY, BREAK_COLUMNS)?;
    let mut ordinals = [0i64, 0i64];
    for b in &itinerary.breaks {
        let ordinal = &mut ordinals[usize::from(b.planned)];
        written += write_break.execute(params![
            publication,
            day,
            itinerary.id,
            itinerary.transporter_id,
            *ordinal,
            i64::from(b.planned),
            b.break_id,
            b.kind,
            b.state,
            b.sequence,
            b.punch_id,
            b.started_at,
            b.ended_at,
            b.planned_start_at,
            b.planned_end_at,
            b.min_duration_ms
        ])?;
        *ordinal += 1;
    }
    Ok(written)
}
/// One shaped itinerary staged under `publication`, inside the caller's transaction: its own rows,
/// those of its unknown stops and of the packages left undelivered or taken off its route, and what
/// it sends of its driver, whose row the days share, staged until `share`. Its compressed response
/// is stored beside them by staging, and kept by a reprocess.
pub(super) fn stage_itinerary(
    db: &Db,
    publication: &str,
    day: &str,
    itinerary: &PreparedItinerary,
) -> Result<()> {
    let rows = &itinerary.rows;
    write_itinerary(db, Writes::Staged, publication, day, rows)?;
    if let Some(driver) = DriverWrite::itinerary(rows) {
        driver.stage(db, publication)?;
    }
    // Keyed by itinerary: the same package taken off one driver's route and undelivered on
    // another's is a row under each.
    let mut write_task =
        db.0.prepare_cached(&added("INSERT", "tasks", TASK_COLUMNS))?;
    let undelivered = itinerary.tasks.iter().filter(|task| task.undelivered());
    let removed = itinerary.inactive.iter().map(|task| (task, 0));
    for (task, active) in undelivered.map(|task| (task, 1)).chain(removed) {
        write_task.execute(params![
            publication,
            day,
            rows.id,
            task.stop_id,
            task.id,
            rows.transporter_id,
            task.tracking_id,
            task.order_id,
            task.task_type,
            task.task_state,
            task.state_context,
            task.execution_status,
            task.address_id,
            task.window_start_at,
            task.window_end_at,
            task.executed_at,
            task.latitude,
            task.longitude,
            task.box_type,
            task.weight,
            task.weight_unit,
            task.length,
            task.width,
            task.height,
            task.volume_unit,
            task.time_windowed,
            task.high_value,
            task.customer_return,
            task.address_type,
            task.events.to_string(),
            active
        ])?;
    }
    let mut write_unknown =
        db.0.prepare_cached(&added("INSERT", "unknown_stops", UNKNOWN_COLUMNS))?;
    for (ordinal, u) in itinerary.unknown_stops.iter().enumerate() {
        write_unknown.execute(params![
            publication,
            day,
            rows.id,
            rows.transporter_id,
            ordinal as i64,
            u.entered_at,
            u.exited_at,
            u.enter_latitude,
            u.enter_longitude,
            u.exit_latitude,
            u.exit_longitude
        ])?;
    }
    Ok(())
}

/// Writes what `publication`'s read sent of its drivers over the rows the days share, where they
/// differ, as its day's read, `day`, now is, widening the days each was seen; then drops it from
/// staging. Inside the caller's transaction.
pub(super) fn share(db: &Db, publication: &str, day: &str) -> Result<()> {
    let columns = DRIVER_COLUMNS.join(",");
    db.exec(
        &format!(
            "INSERT INTO drivers(transporter_id,{columns},first_seen_day,last_seen_day) \
             SELECT transporter_id,{columns},?2,?2 FROM staged_drivers WHERE publication_id=?1 {}",
            shared_update(DRIVER_COLUMNS)
        ),
        params![publication, day],
    )?;
    db.exec(
        "DELETE FROM staged_drivers WHERE publication_id=?",
        [publication],
    )?;
    Ok(())
}

fn sql_value(value: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as Sql;
    match value {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(i64::from(*b)),
        Value::Number(n) => n
            .as_i64()
            .map(Sql::Integer)
            .unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(text) => Sql::Text(text.clone()),
        other => Sql::Text(other.to_string()),
    }
}

#[cfg(test)]
#[path = "../tests/backend/publishing.rs"]
mod tests;
