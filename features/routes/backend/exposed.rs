//! What Routes exposes to every other feature and agent tool: each driver's routes, day by day,
//! read from the rows its own pages read in historical route data; and today in live route data;
//! each driver's latest work phone of a day, today and on a saved day, and whether a number was
//! ever one (`dispatch_routes_contract`).
use super::{RoutesStore, scope::routes_today, work_phones};
use dispatch_core::{
    Error, Result,
    db::{Db, Store, s},
    foundation::{clock, validate},
    manifest::people::Source,
};
use dispatch_routes_contract::{
    Collected, CollectedDay, DayPhones, Driven, DriverRoutes, LastRead, LiveRouteData, MOST_DAYS,
    MOST_IDS, RouteDay, Undelivered,
};
use rusqlite::{Params, params, types::ValueRef};
use serde_json::Value;
use std::collections::HashMap;

/// The days of a range with an active publication at the station, and whether each is final.
const DAYS: &str = "SELECT day,min(mode='final') complete FROM route_publications \
    WHERE station=?1 AND active=1 AND day BETWEEN ?2 AND ?3 GROUP BY day ORDER BY day";
/// Each query below twice: for every driver (?4 is null), and for the IDs in ?4, which finds
/// them by driver first; one query for both would read every driver's rows in the range.
macro_rules! by_driver {
    ($sql:literal, $column:literal, $order:literal) => {
        [
            concat!($sql, " AND ?4 IS NULL ", $order),
            concat!(
                $sql,
                " AND ",
                $column,
                " IN (SELECT value FROM json_each(?4)) ",
                $order
            ),
        ]
    };
}
/// The drivers' itineraries over a range, with their day summaries: those of the IDs given, or
/// every driver's.
const ROUTES: [&str; 2] = by_driver!(
    "SELECT d.publication_id,d.itinerary_id,d.day,d.transporter_id,i.route_code,\
    i.execution_status,i.progress_status,i.vin,i.wave_start_at,i.planned_departure_at,d.departed_at,\
    d.first_stop_at,d.last_stop_at,d.session_end_at,d.stops_total,d.stops_completed,d.delivered,\
    d.not_delivered,d.removed,d.breaks_secs,d.overtime_secs \
    FROM driver_days d JOIN route_publications p ON p.id=d.publication_id AND p.active=1 AND p.station=?1 \
    JOIN itineraries i ON i.publication_id=d.publication_id AND i.itinerary_id=d.itinerary_id \
    WHERE d.day BETWEEN ?2 AND ?3",
    "d.transporter_id",
    "ORDER BY d.day,i.route_code,d.itinerary_id"
);
/// The provider's routes over a range each driver is assigned to and has no itinerary on yet, as
/// before dispatch: those of the IDs given, or every driver's. The route list may name other
/// providers' routes at the station.
const ASSIGNED: [&str; 2] = by_driver!(
    "SELECT r.day,a.value transporter_id,r.route_code,r.route_status,r.progress_status,\
    r.planned_departure_at,r.total_stops FROM routes r \
    JOIN route_publications p ON p.id=r.publication_id AND p.active=1 AND p.station=?1 \
    JOIN json_each(r.transporter_ids) a \
    WHERE r.day BETWEEN ?2 AND ?3 AND r.company_id=p.provider \
    AND NOT EXISTS (SELECT 1 FROM driver_days d WHERE d.publication_id=r.publication_id \
    AND d.transporter_id=a.value AND d.route_code IS r.route_code)",
    "a.value",
    "ORDER BY r.day,r.route_code"
);
/// The drivers' drop-offs over a range that weren't delivered, as the day summaries count them:
/// those of the IDs given, or every driver's. Every task with a row is one. A driver's are found in
/// `tasks_undelivered`, so the terms stay as it has them.
const UNDELIVERED: [&str; 2] = by_driver!(
    "SELECT t.publication_id,t.itinerary_id,t.tracking_id,t.task_state,\
    t.state_context,t.executed_at FROM tasks t \
    JOIN route_publications p ON p.id=t.publication_id AND p.active=1 AND p.station=?1 \
    WHERE t.day BETWEEN ?2 AND ?3 \
    AND t.active=1 AND t.task_type='DROP_OFF' AND t.task_state IS NOT 'DELIVERED'",
    "t.transporter_id",
    "ORDER BY t.executed_at,t.task_id"
);

/// Each driver's routes in historical route data, as `DriverRoutes` reads them.
pub(crate) struct Exposed;
pub(crate) static EXPOSED: Exposed = Exposed;
/// Today in live route data, as `LiveRouteData` reads it.
pub(crate) struct Live;
pub(crate) static LIVE: Live = Live;

impl DriverRoutes for Exposed {
    fn source(&self) -> Source {
        dispatch_cortex::SOURCE
    }
    fn collected(&self, db: &Store, dsp: &str) -> Result<Option<Collected>> {
        let station = db.profile(dsp)?.station_code;
        let row = db.routes_db(dsp)?.one(
            "SELECT min(day) first,max(day) last FROM route_publications WHERE station=? AND active=1",
            [&station],
        )?;
        Ok(row.and_then(|row| {
            Some(Collected {
                from: text(&row, "first")?,
                through: text(&row, "last")?,
            })
        }))
    }
    fn routes(
        &self,
        db: &Store,
        dsp: &str,
        ids: &[String],
        from: &str,
        to: &str,
    ) -> Result<Driven> {
        historical(db, dsp, ids, from, to, Read::Full)
    }
    fn itineraries(
        &self,
        db: &Store,
        dsp: &str,
        ids: &[String],
        from: &str,
        to: &str,
    ) -> Result<Vec<RouteDay>> {
        Ok(historical(db, dsp, ids, from, to, Read::Itineraries)?.routes)
    }
    fn day(&self, db: &Store, dsp: &str, day: &str) -> Result<Driven> {
        validate::days(day, day, 1)?;
        let station = db.profile(dsp)?.station_code;
        driven(&*db.routes_db(dsp)?, &station, None, day, day, Read::Full)
    }
    fn day_phones(&self, db: &Store, dsp: &str, day: &str) -> Result<DayPhones> {
        validate::days(day, day, 1)?;
        let station = db.profile(dsp)?.station_code;
        work_phones::of_day(&*db.routes_db(dsp)?, &station, day)
    }
    fn ever_work_phone(&self, db: &Store, dsp: &str, phone: &str) -> Result<bool> {
        let Some(phone) = work_phones::digits(phone) else {
            return Ok(false);
        };
        Ok(work_phones::ever(&*db.routes_live_db(dsp)?, &phone)?
            || work_phones::ever(&*db.routes_db(dsp)?, &phone)?)
    }
}

impl LiveRouteData for Live {
    fn source(&self) -> Source {
        dispatch_cortex::SOURCE
    }
    fn last_read(&self, db: &Store, dsp: &str) -> Result<Option<LastRead>> {
        let station = db.profile(dsp)?.station_code;
        let held = super::live::held_publication(&*db.routes_live_db(dsp)?)?;
        let Some(held) = held.filter(|row| s(row, "station") == station) else {
            return Ok(None);
        };
        let day = s(&held, "day").to_owned();
        let zone = clock::zone(&db.find_dsp(dsp)?.timezone)?;
        let today = clock::today(&zone);
        let date = clock::date(&day)?;
        if date > today {
            return Ok(None);
        }
        let times = db.reader_day_times(super::LIVE_READER, dsp, &day)?;
        let started_at = times.map(|(start, _)| start);
        let mut stopped_at = times.and_then(|(_, stop)| stop);
        // A disconnected reader can miss its stop. It cannot keep yesterday live.
        if date < today && stopped_at.is_none() {
            let next = date
                .tomorrow()
                .map_err(|_| Error::new("invalid_date", 400))?;
            let midnight = zone
                .to_timestamp(next.at(0, 0, 0, 0))
                .map_err(|_| Error::new("invalid_date", 400))?;
            stopped_at = Some(midnight.as_millisecond());
        }
        Ok(Some(LastRead {
            day,
            started_at,
            stopped_at,
        }))
    }
    fn day(&self, db: &Store, dsp: &str) -> Result<Driven> {
        let day = routes_today(db, dsp)?.to_string();
        self.driven(db, dsp, None, &day, Read::LiveDay)
    }
    fn routes(&self, db: &Store, dsp: &str, ids: &[String], day: &str) -> Result<Driven> {
        validate::days(day, day, 1)?;
        validate::ids(ids, MOST_IDS)?;
        self.driven(db, dsp, Some(ids), day, Read::Live)
    }
    fn day_phones(&self, db: &Store, dsp: &str, day: &str) -> Result<DayPhones> {
        validate::days(day, day, 1)?;
        let station = db.profile(dsp)?.station_code;
        work_phones::of_day(&*db.routes_live_db(dsp)?, &station, day)
    }
}
impl Live {
    fn driven(
        &self,
        db: &Store,
        dsp: &str,
        ids: Option<&[String]>,
        day: &str,
        read: Read,
    ) -> Result<Driven> {
        let station = db.profile(dsp)?.station_code;
        let live = db.routes_live_db(dsp)?;
        if live
            .one(
                "SELECT 1 FROM route_publications WHERE station=? AND day=? AND active=1",
                [&station, day],
            )?
            .is_none()
        {
            return Ok(Driven {
                days: Vec::new(),
                routes: Vec::new(),
            });
        }
        driven(&live, &station, ids, day, day, read)
    }
}

#[derive(PartialEq)]
pub(super) enum Read {
    Full,
    Itineraries,
    Live,
    /// Every driver for a live reader. The live writer also reads every driver, with Live.
    LiveDay,
}

fn historical(
    db: &Store,
    dsp: &str,
    ids: &[String],
    from: &str,
    to: &str,
    read: Read,
) -> Result<Driven> {
    validate::days(from, to, MOST_DAYS)?;
    validate::ids(ids, MOST_IDS)?;
    let station = db.profile(dsp)?.station_code;
    driven(&*db.routes_db(dsp)?, &station, Some(ids), from, to, read)
}

/// What the drivers holding `ids`, or every driver, drove from `from` to `to` at `station` as
/// `routes` holds it, and which of those days were collected. Live, with the routes they're
/// assigned to and haven't started, and without the packages not delivered, which its lists only
/// count. For itineraries alone, omit both collection coverage and package details.
pub(super) fn driven(
    routes: &Db,
    station: &str,
    ids: Option<&[String]>,
    from: &str,
    to: &str,
    read: Read,
) -> Result<Driven> {
    let by = usize::from(ids.is_some());
    let ids = ids.map(serde_json::to_string).transpose()?;
    // One read, so a recollection can't land between the itineraries and their packages.
    routes.transaction(|| {
        let days = if read == Read::Itineraries {
            Vec::new()
        } else {
            routes
                .all(DAYS, params![station, from, to])?
                .iter()
                .map(|row| CollectedDay {
                    day: s(row, "day").into(),
                    complete: row["complete"] == 1,
                })
                .collect()
        };
        let bindings = params![station, from, to, ids];
        let mut driven = if read == Read::LiveDay {
            let mut driven = Vec::new();
            live_rows(routes, ROUTES[by], bindings, |row| {
                driven.push(route_day(row))
            })?;
            live_rows(routes, ASSIGNED[by], bindings, |row| {
                driven.push(planned_day(row))
            })?;
            // The row count was unknown as we read. Keep only the routes that arrived.
            driven.shrink_to_fit();
            driven
        } else {
            let rows = routes.all(ROUTES[by], bindings)?;
            let mut driven: Vec<RouteDay> = rows.iter().map(route_day).collect();
            if read == Read::Live {
                let planned = routes.all(ASSIGNED[by], bindings)?;
                driven.extend(planned.iter().map(planned_day));
            } else if read == Read::Full && !rows.is_empty() {
                let found: HashMap<_, usize> = rows.iter().map(itinerary).zip(0..).collect();
                for row in routes.all(UNDELIVERED[by], bindings)? {
                    if let Some(&at) = found.get(&itinerary(&row)) {
                        driven[at].undelivered.push(undelivered(&row));
                    }
                }
            }
            driven
        };
        if matches!(read, Read::Live | Read::LiveDay) {
            driven.sort_by(|a, b| (&a.day, &a.route_code).cmp(&(&b.day, &b.route_code)));
        }
        Ok(Driven {
            days,
            routes: driven,
        })
    })
}

/// A row's text, when it has some.
fn text(row: &Value, key: &str) -> Option<String> {
    row[key].as_str().map(str::to_owned)
}
/// The publication and itinerary a row belongs to.
fn itinerary(row: &Value) -> (String, String) {
    (
        s(row, "publication_id").to_owned(),
        s(row, "itinerary_id").to_owned(),
    )
}

/// The two kinds of field a route reads, with the same defaults from either source.
trait Fields {
    fn text(&self, key: &str) -> Option<String>;
    fn integer(&self, key: &str) -> Option<i64>;
}
impl Fields for Value {
    fn text(&self, key: &str) -> Option<String> {
        text(self, key)
    }
    fn integer(&self, key: &str) -> Option<i64> {
        self[key].as_i64()
    }
}

/// Borrow one live row at a time instead of collecting the whole day's rows as JSON.
/// As in Db::all, column names are case sensitive and the last of each name wins.
struct LiveRow<'a>(Vec<(&'a str, ValueRef<'a>)>);
impl LiveRow<'_> {
    fn get(&self, key: &str) -> Option<ValueRef<'_>> {
        self.0
            .iter()
            .rev()
            .find_map(|&(name, value)| (name == key).then_some(value))
    }
}

fn live_rows(
    db: &Db,
    sql: &str,
    bindings: impl Params,
    mut take: impl FnMut(&LiveRow<'_>),
) -> Result<()> {
    let mut statement = db.0.prepare_cached(sql)?;
    let mut rows = statement.query(bindings)?;
    while let Some(row) = rows.next()? {
        let columns = row.as_ref();
        let mut fields = Vec::with_capacity(columns.column_count());
        for i in 0..columns.column_count() {
            fields.push((columns.column_name(i)?, row.get_ref(i)?));
        }
        take(&LiveRow(fields));
    }
    Ok(())
}
impl Fields for LiveRow<'_> {
    fn text(&self, key: &str) -> Option<String> {
        match self.get(key)? {
            ValueRef::Text(bytes) => Some(String::from_utf8_lossy(bytes).into_owned()),
            _ => None,
        }
    }
    fn integer(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            ValueRef::Integer(n) => Some(n),
            _ => None,
        }
    }
}

fn route_day(row: &impl Fields) -> RouteDay {
    let count = |key: &str| row.integer(key).unwrap_or(0);
    RouteDay {
        day: row.text("day").unwrap_or_default(),
        driver_id: row.text("transporter_id").unwrap_or_default(),
        route_code: row.text("route_code"),
        status: row.text("execution_status"),
        progress: row.text("progress_status"),
        vin: row.text("vin"),
        wave_start_at: row.integer("wave_start_at"),
        planned_departure_at: row.integer("planned_departure_at"),
        departed_at: row.integer("departed_at"),
        first_delivery_at: row.integer("first_stop_at"),
        last_delivery_at: row.integer("last_stop_at"),
        session_end_at: row.integer("session_end_at"),
        stops: count("stops_total"),
        stops_completed: count("stops_completed"),
        delivered: count("delivered"),
        not_delivered: count("not_delivered"),
        removed: count("removed"),
        breaks_secs: row.integer("breaks_secs"),
        overtime_secs: row.integer("overtime_secs"),
        undelivered: Vec::new(),
    }
}
/// A route a driver is assigned to and hasn't started: as planned, nothing done yet.
fn planned_day(row: &impl Fields) -> RouteDay {
    RouteDay {
        day: row.text("day").unwrap_or_default(),
        driver_id: row.text("transporter_id").unwrap_or_default(),
        route_code: row.text("route_code"),
        status: row.text("route_status"),
        progress: row.text("progress_status"),
        vin: None,
        wave_start_at: None,
        planned_departure_at: row.integer("planned_departure_at"),
        departed_at: None,
        first_delivery_at: None,
        last_delivery_at: None,
        session_end_at: None,
        stops: row.integer("total_stops").unwrap_or(0),
        stops_completed: 0,
        delivered: 0,
        not_delivered: 0,
        removed: 0,
        breaks_secs: None,
        overtime_secs: None,
        undelivered: Vec::new(),
    }
}
fn undelivered(row: &Value) -> Undelivered {
    Undelivered {
        tracking_id: text(row, "tracking_id"),
        state: text(row, "task_state"),
        // Amazon writes NONE where it gives no reason.
        reason: text(row, "state_context").filter(|reason| reason != "NONE"),
        attempted_at: row["executed_at"].as_i64(),
    }
}

#[cfg(test)]
#[path = "../tests/backend/exposed.rs"]
mod tests;
