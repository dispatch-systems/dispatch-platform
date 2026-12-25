//! Live route data: today's routes as the last live read left them, kept in place read by read in a
//! database of its own beside historical route data (`routelive`); emptied as a new day starts, or
//! as the collection its reading's stop queued brings the day to historical route data. A feature
//! reading routes live keeps its reads here. A read is the day's two lists alone, which say how far
//! along each route is: each route's stops and packages come with the day's collection.
mod people_impact;

use people_impact::people_impact;

use super::{
    ADAPTER_VERSION, COLLECTION, DOMAIN, RoutesStore,
    exposed::driven,
    publishing::{DriverWrite, Writes, planned_routes, route_id, write_itinerary, write_routes},
    scope::{day_allowed, day_request, routes_today},
    shaping::{ItineraryRows, Shaper, list_text, text},
    staging::{Staged, blocking},
    work_phones::{Stored, of_day},
};
use dispatch_core::{
    Code, Error, Result, State,
    collection::api::jobs::JobRow,
    db::{Db, Store, at, s},
    ensure,
    foundation::crypto,
    manifest::{
        Counts,
        events::{self, PeopleChanged},
    },
    server::cache::PeopleImpact,
};
use dispatch_cortex::{
    self as cortex,
    discovery::Scope,
    routes::{self, Lists, Mode, Request, listed},
};
use dispatch_routes_contract::{DayPhones, RouteDataChanged};
use jiff::civil::Date;
use rusqlite::params;
use serde_json::Value;
use std::{collections::BTreeSet, sync::Arc, time::Duration};

/// What keeping a live read counted, for its record: the itineraries it listed, and the rows it
/// wrote or deleted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveKept {
    pub listed: u64,
    pub changed: u64,
}
impl LiveKept {
    /// Each count under its name, as a live read's record keeps them.
    pub fn counts(&self) -> Counts {
        vec![("listed", self.listed), ("changed", self.changed)]
    }
}

/// What keeping a live read did, told of once it's committed.
#[derive(Debug, Default)]
struct Kept {
    /// What it counted, for its record.
    counts: LiveKept,
    /// Whether it named a driver live route data didn't.
    named: bool,
    /// Whether it changed what's told of the day (`told`).
    data_changed: bool,
}

/// A live read, checked and shaped, ready to keep: its lists, and each itinerary they name as its
/// own rows.
struct Shaped {
    lists: Lists,
    itineraries: Vec<ItineraryRows>,
}
impl Shaped {
    /// `lists` checked against `request`, in the scope its days are read in, then shaped.
    fn new(lists: Lists, request: &Request) -> Result<Self> {
        lists.validate(request)?;
        request
            .scope_request()
            .validate_scope(&lists.scope)
            .map_err(|_| Error::new("routes_scope_mismatch", 502))?;
        let shaper = Shaper::new(&lists.summaries);
        let itineraries = listed(&lists.summaries, &lists.scope)
            .iter()
            .map(|(id, transporter)| shaper.listed(id, transporter))
            .collect();
        Ok(Self { lists, itineraries })
    }
}

/// What a live read asks Cortex for: a snapshot of today where the DSP is, at its station, as a
/// job asks for a day and as `keep_live` checks the read. Refuses a DSP without a station
/// (`routes_station_required`).
pub fn live_request(store: &Store, dsp: &str) -> Result<Request> {
    let today = routes_today(store, dsp)?.to_string();
    day_request(store, dsp, &today, Mode::Snapshot)
}
/// How far apart live reads for the DSP are to be for now, as Cortex throttles the account its last
/// read was in, live or saved (`routes::pace`): as near as they're asked until one was kept.
pub fn live_pace(store: &Store, dsp: &str) -> Result<Duration> {
    let last = |routes: &Db| {
        routes.one_as::<(String,)>(
            "SELECT provider FROM route_publications WHERE active=1 \
             ORDER BY collected_at DESC LIMIT 1",
            [],
        )
    };
    let account = match last(&*store.routes_live_db(dsp)?)? {
        None => last(&*store.routes_db(dsp)?)?,
        live => live,
    };
    Ok(account.map_or(Duration::ZERO, |(provider,)| {
        routes::pace(&store.config, &provider)
    }))
}

/// Keeps `lists`, a read of today where the DSP is, as live route data's day: checked against what a
/// snapshot of that day at the DSP's station asks, in the scope its days are read in, then kept in
/// place in one transaction, so a reader sees the last read or this one whole. A row new to it is
/// inserted, one that changed is updated, one it no longer holds is deleted and one unchanged is
/// left unwritten; an itinerary it shows no work phone for keeps the one the day's last read stored
/// for it, unless it shows that phone on another driver's itinerary (`work_phones`); and the drivers
/// its route list assigns are named. A day other than the one live route data holds, or another
/// scope, starts it afresh. A read collected no later than the one it holds changes nothing. It
/// tells Driver Match of a driver live route data didn't name (`people.changed`), then every feature
/// that hears it of the day's route data changed (`routes.data_changed`), when it changed who drives
/// or on which work phone: how far along each route is isn't told, as nearly every read changes it.
///
/// It refuses, changing nothing, a day other than today where the DSP is
/// (`routes_day_not_available`); a DSP without a station (`routes_station_required`); lists that
/// aren't the day's or that name no itinerary once the day has had one, which is a lost read
/// (`routes_capture_invalid`, `routes_scope_mismatch`, `routes_source_too_large`); a read taken
/// under another `revision` of the DSP's Cortex connection than it has as the read is written,
/// as once its credentials were replaced or it was disabled (`connection_changed`); and keeping
/// while Routes is off for the DSP (`routes_off`).
pub async fn keep_live(
    state: &Arc<State>,
    dsp: &str,
    lists: Lists,
    revision: i64,
) -> Result<LiveKept> {
    let d = dsp.to_owned();
    let on = move |db: &Store| ensure(db.feature_enabled(&d, COLLECTION)?, "routes_off", 409);
    let read_day = lists.scope.date.clone();
    // Like a job's work, a read has no one to try it again.
    State::patiently(async {
        let (d, day, check) = (dsp.to_owned(), read_day.clone(), on.clone());
        let request = state
            .read(move |db| {
                check(db)?;
                day_request(db, &d, &day, Mode::Snapshot)
            })
            .await?;
        // Checked and shaped on a blocking thread, without the platform lock.
        let shaped = tokio::task::spawn_blocking(move || Shaped::new(lists, &request))
            .await
            .map_err(blocking("routes.keep_failed"))??;
        let kept = state
            .run_scoped_prepared(
                dsp,
                DOMAIN,
                move |db, dsp| {
                    on(db)?;
                    let current = db.connection_revision(dsp, cortex::PROVIDER)? == Some(revision);
                    ensure(current, "connection_changed", 409)?;
                    day_allowed(
                        Mode::Snapshot,
                        &shaped.lists.scope.date,
                        routes_today(db, dsp)?,
                    )?;
                    // Additional proof failures never turn an otherwise valid poll into an error.
                    let impact = people_impact(db, dsp, &shaped).unwrap_or(PeopleImpact::MayChange);
                    Ok((shaped, impact))
                },
                move |db, dsp, mut shaped| keep(db, dsp, &mut shaped),
            )
            .await?;
        if kept.named {
            events::publish(state, dsp, PeopleChanged).await;
        }
        if kept.data_changed {
            events::publish(state, dsp, RouteDataChanged { day: read_day }).await;
        }
        Ok(kept.counts)
    })
    .await
}

/// The live store's one current publication. Inactive rows never identify its read; more than
/// one active scope is ambiguous even though the database's uniqueness rule is per scope.
fn held_publication(db: &Db) -> Result<Option<Value>> {
    let rows = db.all(
        "SELECT id,day,mode,station,service_area_id,provider,timezone,started_at,\
         collected_at,adapter_version FROM route_publications WHERE active=1 LIMIT 2",
        [],
    )?;
    ensure(rows.len() <= 1, "routes_capture_invalid", 502)?;
    Ok(rows.into_iter().next())
}
/// The day `held` is a read of, and the scope it was read in: its station, its service area and
/// the provider there.
fn scope_of(held: &Value) -> [&str; 4] {
    ["day", "station", "service_area_id", "provider"].map(|column| s(held, column))
}

/// What's told of the day `scope` names once a read changes it (`routes.data_changed`), as live
/// route data holds it: each driver's latest work phone, and every driver on a route.
fn told(db: &Db, scope: &Scope) -> Result<(DayPhones, BTreeSet<String>)> {
    let (station, day) = (&scope.station, &scope.date);
    let routes = driven(db, station, None, day, day, true)?.routes;
    let drivers = routes.into_iter().map(|route| route.driver_id);
    Ok((of_day(db, station, day)?, drivers.collect()))
}

/// Keeps a shaped read in the DSP's live route data in place, in one transaction, answering what
/// it did: each of its itineraries that shows no work phone keeps the one the day's last read
/// stored for it (`Stored`). Refuses a read of a day that isn't today as it's written, however long
/// reading and shaping it took.
fn keep(store: &Store, dsp: &str, read: &mut Shaped) -> Result<Kept> {
    let (lists, scope) = (&read.lists, &read.lists.scope);
    let day = scope.date.as_str();
    day_allowed(Mode::Snapshot, day, routes_today(store, dsp)?)?;
    let db = &*store.routes_live_db(dsp)?;
    let mut counts = LiveKept {
        listed: read.itineraries.len() as u64,
        changed: 0,
    };
    db.transaction(|| {
        let before = told(db, scope)?;
        let held = held_publication(db)?;
        let read_in = [day, &scope.station, &scope.service_area_id, &scope.provider];
        let publication = match held.as_ref().filter(|held| scope_of(held) == read_in) {
            Some(row) => {
                if s(row, "collected_at") >= at(lists.finished_at).as_str() {
                    return Ok(Kept {
                        counts,
                        ..Kept::default()
                    });
                }
                ensure(
                    !read.itineraries.is_empty()
                        || db.count(
                            "SELECT count(*) FROM itineraries WHERE publication_id=?",
                            [s(row, "id")],
                        )? == 0,
                    "routes_capture_invalid",
                    502,
                )?;
                s(row, "id").to_owned()
            }
            None => {
                // Starting afresh clears the live store even when only inactive rows remain:
                // their shared names must not carry into a new live day.
                if held.is_some()
                    || db.one("SELECT 1 FROM route_publications LIMIT 1", [])?.is_some()
                {
                    empty(db)?;
                }
                let publication = crypto::id("routes")?;
                db.exec(
                    "INSERT INTO route_publications(id,job_id,day,station,service_area_id,provider,\
                     timezone,mode,started_at,collected_at,active,route_count,itinerary_count,\
                     stop_count,task_count,adapter_version) VALUES (?,?,?,?,?,?,?,?,?,?,1,0,0,0,0,?)",
                    params![
                        publication,
                        // No job's.
                        publication,
                        day,
                        scope.station,
                        scope.service_area_id,
                        scope.provider,
                        scope.timezone,
                        Mode::Snapshot.as_str(),
                        at(lists.started_at),
                        at(lists.finished_at),
                        ADAPTER_VERSION
                    ],
                )?;
                publication
            }
        };
        Stored::of(db, &publication)?.keep_in(&mut read.itineraries);
        let itineraries = &read.itineraries;
        let drivers = db.count("SELECT count(*) FROM drivers", [])?;
        let routes = planned_routes(lists);
        let mut changed = write_routes(db, Writes::InPlace, &publication, day, routes)?
            + prune_routes(db, &publication, routes)?;
        for driver in assigned_drivers(&scope.provider, &lists.route_summaries, itineraries) {
            changed += driver.keep(db, day)?;
        }
        for itinerary in itineraries {
            changed += write_itinerary(db, Writes::InPlace, &publication, day, itinerary)?
                + prune_breaks(db, &publication, itinerary)?;
            if let Some(driver) = DriverWrite::itinerary(itinerary) {
                changed += driver.keep(db, day)?;
            }
        }
        changed += prune_itineraries(db, &publication, itineraries)?;
        counts.changed = changed as u64;
        // Every itinerary listed, each once.
        ensure(
            db.count(
                "SELECT count(*) FROM itineraries WHERE publication_id=?",
                [&publication],
            )? == itineraries.len() as i64,
            "routes_capture_invalid",
            502,
        )?;
        db.exec(
            "UPDATE route_publications SET timezone=?,started_at=?,collected_at=?,\
             route_count=?,itinerary_count=?,stop_count=?,task_count=?,adapter_version=? WHERE id=?",
            params![
                scope.timezone,
                at(lists.started_at),
                at(lists.finished_at),
                routes.len() as i64,
                itineraries.len() as i64,
                itineraries.iter().map(|i| i.day.stops_total).sum::<i64>(),
                itineraries.iter().map(|i| i.day.tasks_total).sum::<i64>(),
                // Every row is this read's now, shaped as it was.
                ADAPTER_VERSION,
                publication
            ],
        )?;
        Ok(Kept {
            counts,
            named: db.count("SELECT count(*) FROM drivers", [])? > drivers,
            data_changed: told(db, scope)? != before,
        })
    })
}
/// Deletes the planned routes live route data's day holds that `routes` no longer lists. Answers
/// the rows deleted.
fn prune_routes(db: &Db, publication: &str, routes: &[Value]) -> Result<usize> {
    let kept: Vec<String> = routes.iter().map(route_id).collect();
    db.exec(
        "DELETE FROM routes WHERE publication_id=?1 AND route_id NOT IN (SELECT value FROM json_each(?2))",
        params![publication, serde_json::to_string(&kept)?],
    )
}
/// What the route list sends of a driver it assigns: their phone and company come with their
/// itinerary.
const ASSIGNED_COLUMNS: &[&str] = &["first_name", "last_name", "initials", "person_type"];
/// The drivers the provider's routes on the day's route list assign who have none of
/// `itineraries`, the read's, in the order it names them, one named twice included: a driver
/// assigned to a route is known before their itinerary is read, which names them from then on. Their
/// work phone isn't sent: before a driver signs in, the list shows the last phone they had.
fn assigned_drivers(
    provider: &str,
    route_summaries: &Value,
    itineraries: &[ItineraryRows],
) -> Vec<DriverWrite> {
    // A set, so no itinerary is looked through for every driver assigned.
    let present: BTreeSet<&str> = itineraries
        .iter()
        .map(|i| i.transporter_id.as_str())
        .collect();
    let routes = route_summaries["rmsRouteSummaries"].as_array();
    let assigned: BTreeSet<String> = routes
        .into_iter()
        .flatten()
        .filter(|route| text(&route["companyId"]).as_deref() == Some(provider))
        .flat_map(|route| route["transporters"].as_array().into_iter().flatten())
        .filter_map(|transporter| text(&transporter["transporterId"]))
        .filter(|id| !present.contains(id.as_str()))
        .collect();
    let mut drivers = Vec::new();
    for person in route_summaries["transporters"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(id) = text(&person["transporterId"]).filter(|id| assigned.contains(id)) else {
            continue;
        };
        drivers.push(DriverWrite::new(
            id,
            person,
            ASSIGNED_COLUMNS,
            vec![
                text(&person["initials"]).into(),
                list_text(&person["personType"]).into(),
            ],
        ));
    }
    drivers
}
/// Deletes the breaks live route data's day holds of an itinerary past those its read shows. Answers
/// the rows deleted.
fn prune_breaks(db: &Db, publication: &str, itinerary: &ItineraryRows) -> Result<usize> {
    let planned = itinerary.breaks.iter().filter(|b| b.planned).count();
    let taken = itinerary.breaks.len() - planned;
    db.exec(
        "DELETE FROM breaks WHERE publication_id=?1 AND itinerary_id=?2 \
         AND ordinal>=CASE planned WHEN 1 THEN ?4 ELSE ?3 END",
        params![publication, itinerary.id, taken as i64, planned as i64],
    )
}
/// Deletes the itineraries live route data's day holds that its read no longer lists, with their
/// breaks. Answers the rows deleted.
fn prune_itineraries(db: &Db, publication: &str, itineraries: &[ItineraryRows]) -> Result<usize> {
    let listed: Vec<&str> = itineraries.iter().map(|i| i.id.as_str()).collect();
    let listed = serde_json::to_string(&listed)?;
    let mut deleted = 0;
    for table in ["itineraries", "driver_days", "breaks"] {
        deleted += db.exec(
            &format!(
                "DELETE FROM {table} WHERE publication_id=?1 \
                 AND itinerary_id NOT IN (SELECT value FROM json_each(?2))"
            ),
            params![publication, listed],
        )?;
    }
    Ok(deleted)
}
/// Empties live route data, inside the caller's transaction: every read and driver, and what a
/// release before kept of each route's own response.
fn empty(db: &Db) -> Result<()> {
    for table in [
        "tasks",
        "stops",
        "route_raw",
        "breaks",
        "unknown_stops",
        "driver_days",
        "itineraries",
        "routes",
        "route_publications",
        "addresses",
        "drivers",
    ] {
        db.exec(&format!("DELETE FROM {table}"), [])?;
    }
    Ok(())
}

/// Empties live route data, as a new day starts, and gives back the file's space, its log's with
/// it; then tells every feature that hears it that the route data of the day it held changed
/// (`routes.data_changed`), each time, so a call made again after one that couldn't give the space
/// back tells them too, of today where the DSP is, as it holds no day by then.
/// Refuses while Routes is off for the DSP (`routes_off`).
pub async fn clear_live(state: &Arc<State>, dsp: &str) -> Result<()> {
    let d = dsp.to_owned();
    let day = State::patiently(state.write(
        dispatch_core::Changes::Domain(d.clone(), DOMAIN),
        move |db| {
            ensure(db.feature_enabled(&d, COLLECTION)?, "routes_off", 409)?;
            let live = db.routes_live_db(&d)?;
            let held = live.transaction(|| {
                let held = held_publication(&live)?;
                empty(&live)?;
                Ok(held.map(|row| s(&row, "day").to_owned()))
            })?;
            live.0
                .execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
            match held {
                Some(day) => Ok(day),
                None => Ok(routes_today(db, &d)?.to_string()),
            }
        },
    ))
    .await?;
    events::publish(state, dsp, RouteDataChanged { day }).await;
    Ok(())
}

/// The key of the job a stopped live day is collected by.
fn stopped_key(day: &str) -> String {
    format!("routes:live:{day}")
}
/// Whether `job` is the one a stop queued to collect `day`: no request's ID makes its key
/// (`validate::request_id`).
pub(super) fn stopped(job: &JobRow, day: &str) -> bool {
    job.idempotency_key == stopped_key(day)
}
/// What queueing a stopped day is refused with once nothing is left to queue: its job was queued
/// already, asked for otherwise than it would be now, or the DSP no longer keeps the day.
const NOTHING_TO_QUEUE: &[Code] = &[
    Code::new("idempotency_conflict"),
    Code::new("routes_day_outside_retention"),
];
/// Queues the standard collection of `day` into historical route data, as the reading of it live
/// stops: once however often it's asked, a final read once the day is over where the DSP is, a
/// snapshot until then. Its publication then empties live route data of the day
/// (`publish_routes`), which keeps it until then. Refuses while Routes is off for the DSP
/// (`routes_off`), and as queueing a collection does.
pub async fn collect_live_day(state: &Arc<State>, dsp: &str, day: Date) -> Result<()> {
    let (d, day) = (dsp.to_owned(), day.to_string());
    // Like a job's work, a stop has no one to try it again. The jobs' scheduler looks for what's
    // queued on its own.
    let queued = State::patiently(state.write(dispatch_core::Changes::Nothing, move |db| {
        ensure(db.feature_enabled(&d, COLLECTION)?, "routes_off", 409)?;
        let mode = match day_allowed(Mode::Final, &day, routes_today(db, &d)?) {
            Ok(()) => Mode::Final,
            Err(_) => Mode::Snapshot,
        };
        db.enqueue_routes(&d, None, &stopped_key(&day), Some(&day), mode, 1)
    }))
    .await;
    match queued {
        Err(error) if error.is_any(NOTHING_TO_QUEUE) => Ok(()),
        queued => queued.map(drop),
    }
}
/// The work phones live route data keeps of the day `staged` read, in the same scope: none of
/// another's.
pub(super) fn phones(live: &Db, staged: &Staged) -> Result<Stored> {
    let read_in = [
        staged.day.as_str(),
        &staged.station,
        &staged.service_area_id,
        &staged.provider,
    ];
    match held_publication(live)? {
        Some(held) if scope_of(&held) == read_in => Stored::of(live, s(&held, "id")),
        _ => Ok(Stored::default()),
    }
}
/// Empties live route data of `day`, inside the caller's transaction: whether it held it. The file
/// keeps its space until the next day starts (`clear_live`).
pub(super) fn end(live: &Db, day: &str) -> Result<bool> {
    let holds = held_publication(live)?.is_some_and(|held| s(&held, "day") == day);
    if holds {
        empty(live)?;
    }
    Ok(holds)
}

#[cfg(test)]
#[path = "../tests/backend/live.rs"]
mod tests;
