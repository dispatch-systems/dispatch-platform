//! Writing a captured day into the database: its route list, each itinerary with its stops,
//! tasks and packages as `rows` flattens them, and every response whole, compressed; then
//! making it the day's read. A day being staged has its rows added under a publication of its
//! own. Live route data's one day is kept in place, read by read, and holds of each itinerary
//! only its own rows, as its lists give them.
//!
//! Three quarters of a day's rows would be the tasks its drivers delivered or picked up, which
//! its responses hold too, compressed. A staged day writes no row for those (`let_go`): it
//! names the itineraries that hold each package in `package_days`, and its reads take those
//! tasks from the stored response (`reads::stored_tasks`). Its undelivered and removed tasks
//! are rows, which what other features read of a day's drivers is made of.
use super::{
    rows::TaskRow,
    shaping::{ItineraryRows, PreparedItinerary, flag, integer, list_text, number, stamp, text},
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
/// day (`work_phones`), and what the new one sent of the drivers and addresses the days share is
/// written over them. A day collected no later is left inactive itself, changing nothing
/// a read shows. Either way `sweep_routes` deletes what's inactive in small steps; only flags, the
/// new read's kept phones, its drivers and the few addresses `share_ahead` left change here, so
/// the platform lock is held for moments. Answers whether it is the day's read now. One with no
/// itinerary, of a day either of those has some of, is a lost read, refused
/// (`routes_capture_invalid`).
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
const STOP_COLUMNS: &[&str] = &[
    "publication_id",
    "day",
    "itinerary_id",
    "stop_id",
    "sequence",
    "address_id",
    "stop_type",
    "route_code",
    "planned_start_at",
    "planned_end_at",
    "expected_start_at",
    "actual_start_at",
    "flags",
];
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
/// What a read sends of an address and a driver the days share, beside the days each was seen.
const ADDRESS_COLUMNS: &[&str] = &[
    "address1",
    "address2",
    "address3",
    "city",
    "state",
    "postal_code",
    "latitude",
    "longitude",
];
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
/// The statement staging a row of `table`, which the days share, under a publication: its `key` and
/// `columns`, until `share`.
fn staged(table: &str, key: &str, columns: &[&str]) -> String {
    let all: Vec<&str> = ["publication_id", key]
        .into_iter()
        .chain(columns.iter().copied())
        .collect();
    added("INSERT OR REPLACE", &format!("staged_{table}"), &all)
}
/// What a row the days share does over the one there, its `key` held already: its `columns`
/// written and the days it was seen widened, only where that changes something.
fn shared_update(table: &str, key: &str, columns: &[&str]) -> String {
    let seen = ["first_seen_day", "last_seen_day"];
    let widened = widened_seen(table, "excluded.first_seen_day", "excluded.last_seen_day");
    let set = columns
        .iter()
        .map(|c| format!("{c}=excluded.{c}"))
        .chain(seen.iter().zip(&widened).map(|(c, w)| format!("{c}={w}")));
    let now = columns.iter().chain(&seen).map(|c| format!("{table}.{c}"));
    let then = columns
        .iter()
        .map(|c| format!("excluded.{c}"))
        .chain(widened.iter().cloned());
    format!(
        "ON CONFLICT({key}) DO UPDATE SET {} WHERE ({}) IS NOT ({})",
        list(set),
        list(now),
        list(then),
    )
}
/// Prospective seen values, shared by the upsert and the read-only live proof. Keep the
/// SQLite NULL/type/collation behavior in one place instead of approximating min/max in Rust.
pub(super) fn widened_seen(table: &str, first: &str, last: &str) -> [String; 2] {
    [
        format!("min({table}.first_seen_day,{first})"),
        format!("max({table}.last_seen_day,{last})"),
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
        let sql = staged("drivers", "transporter_id", self.columns);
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
            shared_update("drivers", "transporter_id", self.columns),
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
/// those of its stops, tasks and unknown stops, and what it sends of the driver and addresses the
/// days share, staged until `share`. Its compressed response is stored beside them by staging, and
/// kept by a reprocess. A task it lets go has no row: its package is named for the day instead.
pub(super) fn stage_itinerary(
    db: &Db,
    publication: &str,
    day: &str,
    itinerary: &PreparedItinerary,
) -> Result<()> {
    let (connection, rows) = (&db.0, &itinerary.rows);
    write_itinerary(db, Writes::Staged, publication, day, rows)?;
    if let Some(driver) = DriverWrite::itinerary(rows) {
        driver.stage(db, publication)?;
    }
    let mut write_stop =
        connection.prepare_cached(&added("INSERT OR REPLACE", "stops", STOP_COLUMNS))?;
    for stop in &itinerary.stops {
        write_stop.execute(params![
            publication,
            day,
            rows.id,
            stop.id,
            stop.sequence,
            stop.address_id,
            stop.stop_type,
            stop.route_code,
            stop.planned_start_at,
            stop.planned_end_at,
            stop.expected_start_at,
            stop.actual_start_at,
            stop.flags.to_string()
        ])?;
    }
    // Keyed by itinerary: the same package removed from one driver and active on
    // another is a row under each. Within one itinerary the active row wins.
    let mut write_task =
        connection.prepare_cached(&added("INSERT OR IGNORE", "tasks", TASK_COLUMNS))?;
    let mut name_package = connection.prepare_cached(
        "INSERT OR IGNORE INTO package_days(tracking_id,publication_id,itinerary_id) \
         VALUES (?,?,?)",
    )?;
    for (task, active) in tasks(itinerary) {
        if let_go(task, active) {
            if let Some(tracking) = &task.tracking_id {
                name_package.execute(params![tracking, publication, rows.id])?;
            }
            continue;
        }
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
        connection.prepare_cached(&added("INSERT", "unknown_stops", UNKNOWN_COLUMNS))?;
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
    let mut write_address =
        connection.prepare_cached(&staged("addresses", "address_id", ADDRESS_COLUMNS))?;
    for address in &itinerary.addresses {
        let Some(id) = text(&address["addressId"]) else {
            continue;
        };
        write_address.execute(params![
            publication,
            id,
            text(&address["address1"]),
            text(&address["address2"]),
            text(&address["address3"]),
            text(&address["city"]),
            text(&address["state"]),
            text(&address["postalCode"]),
            number(&address["geocode"]["latitude"]),
            number(&address["geocode"]["longitude"])
        ])?;
    }
    Ok(())
}
/// Whether a staged day writes no row for a task: one on the route that its driver delivered
/// or picked up. An undelivered drop-off and a task removed from the route keep theirs.
fn let_go(task: &TaskRow, active: i64) -> bool {
    active == 1
        && (task.task_type.as_deref() == Some("PICK_UP")
            || task.task_state.as_deref() == Some("DELIVERED"))
}
/// An itinerary's tasks with whether each is active: its active ones, then those removed from it
/// that it doesn't also hold active, since within one itinerary the active row wins.
fn tasks(itinerary: &PreparedItinerary) -> impl Iterator<Item = (&TaskRow, i64)> {
    let active: std::collections::HashSet<&str> =
        itinerary.tasks.iter().map(|t| t.id.as_str()).collect();
    let removed = itinerary.inactive.iter();
    let removed = removed.filter(move |t| !active.contains(t.id.as_str()));
    itinerary
        .tasks
        .iter()
        .map(|t| (t, 1))
        .chain(removed.map(|t| (t, 0)))
}
/// How many addresses one step of `share_ahead` takes.
const SHARED_STEP: i64 = 1000;

/// Shares the next of the addresses `publication`'s read sent, after the ID `after`, before `day`
/// becomes its read, so publishing it has few to write: those new to the DSP, and those that only
/// widen the days they were seen, which no read shows. One held with other words waits for `share`.
/// All stay staged, since another day may be published over them before this one is, and `share`
/// writes what then differs. Answers the last ID it took, none once no more are left.
pub(super) fn share_ahead(
    db: &Db,
    publication: &str,
    day: &str,
    after: &str,
) -> Result<Option<String>> {
    let last = db.one_as::<(Option<String>,)>(
        "SELECT max(address_id) FROM (SELECT address_id FROM staged_addresses \
         WHERE publication_id=? AND address_id>? ORDER BY address_id LIMIT ?)",
        params![publication, after, SHARED_STEP],
    )?;
    let Some((Some(last),)) = last else {
        return Ok(None);
    };
    let of = |table: &str| {
        let columns = ADDRESS_COLUMNS.iter().map(|c| format!("{table}.{c}"));
        columns.collect::<Vec<_>>().join(",")
    };
    let step = format!(
        "publication_id=?1 AND address_id>?2 AND address_id<=?3 AND NOT EXISTS (SELECT 1 \
         FROM addresses held WHERE held.address_id=staged_addresses.address_id \
         AND ({}) IS NOT ({}))",
        of("held"),
        of("staged_addresses"),
    );
    db.exec(
        &merged("addresses", "address_id", ADDRESS_COLUMNS, "?4", &step),
        params![publication, after, last, day],
    )?;
    Ok(Some(last))
}

/// The staged rows of `table` that `rows` picks, written over the ones the days share as seen on
/// `day`.
fn merged(table: &str, key: &str, columns: &[&str], day: &str, rows: &str) -> String {
    let all = std::iter::once(key).chain(columns.iter().copied());
    let names = all.clone().chain(["first_seen_day", "last_seen_day"]);
    let selected = all.chain([day, day]);
    format!(
        "INSERT INTO {table}({}) SELECT {} FROM staged_{table} WHERE {rows} {}",
        names.collect::<Vec<_>>().join(","),
        selected.collect::<Vec<_>>().join(","),
        shared_update(table, key, columns),
    )
}

/// Writes what `publication`'s read sent of the drivers and addresses the days share over them,
/// where they differ, as its day's read, `day`, now is, widening the days each was seen; then
/// drops it from staging. Inside the caller's transaction.
pub(super) fn share(db: &Db, publication: &str, day: &str) -> Result<()> {
    for (table, key, columns) in [
        ("addresses", "address_id", ADDRESS_COLUMNS),
        ("drivers", "transporter_id", DRIVER_COLUMNS),
    ] {
        db.exec(
            &merged(table, key, columns, "?2", "publication_id=?1"),
            params![publication, day],
        )?;
    }
    for table in ["staged_addresses", "staged_drivers"] {
        db.exec(
            &format!("DELETE FROM {table} WHERE publication_id=?"),
            [publication],
        )?;
    }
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
