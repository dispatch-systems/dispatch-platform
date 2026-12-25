//! Live route data: today's routes as the last whole live read left them, kept in place read by
//! read in a database of its own beside historical route data (`routelive`); emptied as a new day
//! starts, or as the collection its reading's stop queued brings the day to historical route data.
//! A feature reading routes live keeps its reads here.
mod people_impact;

use people_impact::people_impact;

use super::{
    ADAPTER_VERSION, COLLECTION, DOMAIN, RoutesStore,
    publishing::{
        Changes, DriverWrite, Writes, gone, route_id, shared, shared_row, write_itinerary,
        write_raw, write_routes, write_shared,
    },
    scope::{day_allowed, day_request, routes_today},
    shaping::{PreparedItinerary, PreparedResponse, Shaper, list_text, prepare_lists, text},
    staging::{Staged, blocking},
    work_phones::{PHONES_SINCE, Stored},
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
    routes::{Capture, Mode, Request},
};
use dispatch_routes_contract::RouteDataChanged;
use jiff::civil::Date;
use rusqlite::params;
use serde_json::Value;
use std::sync::Arc;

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
#[derive(Debug)]
struct Kept {
    /// What it counted, for its record.
    counts: LiveKept,
    /// Whether it named a driver live route data didn't.
    named: bool,
    /// Whether it changed what the day's readers read: the day's own rows, its routes and
    /// itineraries with what they hold, or the day itself, one live route data didn't hold, or held
    /// as shaped before itineraries kept their phones, whose phones they read from then on, though
    /// it shows none. Not the drivers and addresses the days share, which no reader of the day reads,
    /// as a driver's phone gone from their record while their itinerary keeps it; nor the responses
    /// kept whole beside them, which a read changes each time Cortex answers its list
    /// (`backendTime`).
    data_changed: bool,
}

/// A whole live read, checked and shaped, ready to keep: its lists with their responses
/// compressed as they're stored, and each itinerary's rows.
struct Shaped {
    lists: Capture,
    responses: Vec<PreparedResponse>,
    itineraries: Vec<PreparedItinerary>,
}
impl Shaped {
    /// `capture` checked whole against `request`, in the scope its days are read in, then shaped.
    fn new(mut capture: Capture, request: &Request) -> Result<Self> {
        capture.validate(request)?;
        // A list without its itineraries names none only by mistake.
        ensure(
            capture.summaries["itinerarySummaries"].is_array(),
            "routes_capture_invalid",
            502,
        )?;
        request
            .scope_request()
            .validate_scope(&capture.scope)
            .map_err(|_| Error::new("routes_scope_mismatch", 502))?;
        let shaper = Shaper::new(&capture);
        // Each itinerary's response goes as its rows are made, so only one is held twice.
        let itineraries = std::mem::take(&mut capture.itineraries)
            .into_iter()
            .map(|captured| shaper.shape(&captured))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            responses: prepare_lists(&capture)?,
            lists: capture,
            itineraries,
        })
    }
}

/// How many of a read's itineraries are compared in one turn. A write waits for the turn to end,
/// so it's kept to a few milliseconds.
const COMPARED_ITINERARIES: usize = 4;

/// The read live route data held as another's rows were compared with it, and which of those rows
/// it didn't hold.
struct Compared {
    publication: String,
    collected_at: String,
    changes: Changes,
}
impl Compared {
    /// What was found, if `held` is still the read it was found against.
    fn against(&self, held: &Value) -> Option<&Changes> {
        (self.publication == s(held, "id") && self.collected_at == s(held, "collected_at"))
            .then_some(&self.changes)
    }
}

/// Compares a shaped read with the one live route data holds of its day, a few itineraries at a
/// time beside every reader, ahead of keeping it. None if it holds none of that day, whose rows
/// are all new. `on` is asked before each few, as what's compared is the DSP's.
async fn compare(
    state: &Arc<State>,
    dsp: &str,
    mut shaped: Shaped,
    on: impl Fn(&Store) -> Result<()> + Clone + Send + 'static,
) -> Result<(Shaped, Option<Compared>)> {
    let (d, check, day) = (dsp.to_owned(), on.clone(), shaped.lists.scope.date.clone());
    let held = state
        .read(move |db| {
            check(db)?;
            held_publication(&*db.routes_live_db(&d)?)
        })
        .await?;
    let Some(held) = held.filter(|held| s(held, "day") == day) else {
        return Ok((shaped, None));
    };
    let mut compared = Compared {
        publication: s(&held, "id").to_owned(),
        collected_at: s(&held, "collected_at").to_owned(),
        changes: Changes::default(),
    };
    for from in (0..shaped.itineraries.len()).step_by(COMPARED_ITINERARIES) {
        let (d, check) = (dsp.to_owned(), on.clone());
        (shaped, compared) = state
            .read(move |db| {
                check(db)?;
                let live = &*db.routes_live_db(&d)?;
                let (day, publication) = (&shaped.lists.scope.date, &compared.publication);
                live.transaction(|| {
                    let few = shaped
                        .itineraries
                        .iter()
                        .skip(from)
                        .take(COMPARED_ITINERARIES);
                    for itinerary in few {
                        compared
                            .changes
                            .compare(live, publication, day, itinerary)?;
                    }
                    Ok(())
                })?;
                Ok((shaped, compared))
            })
            .await?;
    }
    Ok((shaped, Some(compared)))
}

/// What a live read asks Cortex for: a snapshot of today where the DSP is, at its station, as a
/// job asks for a day and as `keep_live` checks the read. Refuses a DSP without a station
/// (`routes_station_required`).
pub fn live_request(store: &Store, dsp: &str) -> Result<Request> {
    let today = routes_today(store, dsp)?.to_string();
    day_request(store, dsp, &today, Mode::Snapshot)
}

/// Keeps `capture`, a whole read of today where the DSP is, as live route data's day: checked
/// whole against what a snapshot of that day at the DSP's station asks, in the scope its days are
/// read in, compared with the read held beside its readers, then kept in place in one transaction,
/// so a reader sees the last read or this one whole. A row new to it is inserted, one that changed
/// is updated, one it no longer holds is deleted and one unchanged is left unwritten; an itinerary
/// it shows no work phone for keeps the one the day's last read stored for it, unless it shows that
/// phone on another driver's itinerary (`work_phones`); and the drivers its route list assigns are
/// named. A day other than the one live route data holds, or another scope, starts it afresh. A read
/// collected no later than the one it holds changes nothing. It tells Driver Match of a driver live
/// route data didn't name (`people.changed`), then every feature that hears it of the day's route
/// data changed, when it changed what the day's readers read (`routes.data_changed`).
///
/// It refuses, changing nothing, a day other than today where the DSP is
/// (`routes_day_not_available`); a DSP without a station (`routes_station_required`); a read that
/// isn't whole, or a list naming no itinerary once the day has had one, which is a lost read
/// (`routes_capture_invalid`, `routes_scope_mismatch`, `routes_source_too_large`); a read taken
/// under another `revision` of the DSP's Cortex connection than it has as the read is written,
/// as once its credentials were replaced or it was disabled (`connection_changed`); and keeping
/// while Routes is off for the DSP (`routes_off`).
pub async fn keep_live(
    state: &Arc<State>,
    dsp: &str,
    capture: Capture,
    revision: i64,
) -> Result<LiveKept> {
    let d = dsp.to_owned();
    let on = move |db: &Store| ensure(db.feature_enabled(&d, COLLECTION)?, "routes_off", 409);
    let read_day = capture.scope.date.clone();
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
        let shaped = tokio::task::spawn_blocking(move || Shaped::new(capture, &request))
            .await
            .map_err(blocking("routes.keep_failed"))??;
        let (shaped, compared) = compare(state, dsp, shaped, on.clone()).await?;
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
                move |db, dsp, mut shaped| keep(db, dsp, &mut shaped, compared.as_ref()),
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

/// Keeps a shaped read in the DSP's live route data in place, in one transaction, answering what
/// it did: each of its itineraries that shows no work phone keeps the one the day's last read
/// stored for it (`Stored`). Of its stops, tasks and addresses it writes those `compared` found
/// changed, or asks each once live route data holds another read than they were compared with.
/// Refuses a read of a day that isn't today as it's written, however long reading and shaping it
/// took.
fn keep(store: &Store, dsp: &str, read: &mut Shaped, compared: Option<&Compared>) -> Result<Kept> {
    let (lists, scope) = (&read.lists, &read.lists.scope);
    let day = scope.date.as_str();
    day_allowed(Mode::Snapshot, day, routes_today(store, dsp)?)?;
    let db = &*store.routes_live_db(dsp)?;
    let listed: Vec<String> = read.itineraries.iter().map(|i| i.id.clone()).collect();
    db.transaction(|| {
        let held = held_publication(db)?;
        let read_in = [day, &scope.station, &scope.service_area_id, &scope.provider];
        let same = held.as_ref().filter(|held| scope_of(held) == read_in);
        let writes = Writes::InPlace(same.zip(compared).and_then(|(row, c)| c.against(row)));
        let (publication, anew) = match same {
            Some(row) => {
                if s(row, "collected_at") >= at(lists.finished_at).as_str() {
                    let counts = LiveKept {
                        listed: listed.len() as u64,
                        ..LiveKept::default()
                    };
                    return Ok(Kept {
                        counts,
                        named: false,
                        data_changed: false,
                    });
                }
                ensure(
                    !listed.is_empty()
                        || db.count(
                            "SELECT count(*) FROM itineraries WHERE publication_id=?",
                            [s(row, "id")],
                        )? == 0,
                    "routes_capture_invalid",
                    502,
                )?;
                let unextracted = row["adapter_version"]
                    .as_i64()
                    .is_none_or(|version| version < PHONES_SINCE);
                (s(row, "id").to_owned(), unextracted)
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
                        lists.mode.as_str(),
                        at(lists.started_at),
                        at(lists.finished_at),
                        ADAPTER_VERSION
                    ],
                )?;
                (publication, true)
            }
        };
        Stored::of(db, &publication)?.keep_in(&mut read.itineraries);
        let drivers = db.count("SELECT count(*) FROM drivers", [])?;
        let routes = lists.route_summaries["rmsRouteSummaries"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        // The rows the day's readers read, counted apart from the rows the days share and the
        // responses kept whole beside them.
        let mut read_rows = write_routes(db, writes, &publication, day, routes)?
            + prune_routes(db, &publication, routes)?;
        let mut shared = write_assigned(
            db,
            day,
            &scope.provider,
            &lists.route_summaries,
            &read.itineraries,
        )?;
        let mut raw = 0;
        for response in &read.responses {
            raw += write_raw(
                db,
                writes,
                &publication,
                response.name,
                response.bytes,
                &response.body,
            )?;
        }
        for itinerary in &read.itineraries {
            let name = format!("itinerary:{}", itinerary.id);
            read_rows += write_itinerary(db, writes, &publication, day, itinerary)?;
            shared += write_shared(db, writes, &publication, day, itinerary)?;
            raw += write_raw(
                db,
                writes,
                &publication,
                &name,
                itinerary.raw_bytes,
                &itinerary.raw,
            )?;
            read_rows += prune_itinerary(db, writes, &publication, itinerary)?;
        }
        // An itinerary no longer listed goes with its response.
        read_rows += prune_itineraries(db, &publication, &listed)?;
        // Every itinerary listed, each once.
        ensure(
            db.count(
                "SELECT count(*) FROM itineraries WHERE publication_id=?",
                [&publication],
            )? == listed.len() as i64,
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
                listed.len() as i64,
                read.itineraries.iter().map(|i| i.stops.len()).sum::<usize>() as i64,
                read.itineraries.iter().map(|i| i.tasks.len()).sum::<usize>() as i64,
                // Every row is this read's now, shaped as it was.
                ADAPTER_VERSION,
                publication
            ],
        )?;
        let counts = LiveKept {
            listed: listed.len() as u64,
            changed: (read_rows + shared + raw) as u64,
        };
        Ok(Kept {
            counts,
            named: db.count("SELECT count(*) FROM drivers", [])? > drivers,
            data_changed: anew || read_rows > 0,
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
/// `itineraries`, the read's, written over the rows of the drivers live route data names where
/// they changed, inside the caller's transaction: a driver assigned to a route is known before
/// their itinerary is read, which names them from then on. Their work phone is left as it was:
/// before a driver signs in, the list shows the last phone they had. Answers the rows written.
fn write_assigned(
    db: &Db,
    day: &str,
    provider: &str,
    route_summaries: &Value,
    itineraries: &[PreparedItinerary],
) -> Result<usize> {
    let mut upsert =
        db.0.prepare_cached(&shared("drivers", "transporter_id", ASSIGNED_COLUMNS))?;
    let mut written = 0;
    for driver in assigned_drivers(provider, route_summaries, itineraries) {
        written += upsert.execute(shared_row(Writes::InPlace(None), "", day, driver.sent()))?;
    }
    Ok(written)
}

/// In the same order as the route-list writer, including duplicate transporter records.
/// The set avoids scanning every itinerary for every assigned driver.
fn assigned_drivers(
    provider: &str,
    route_summaries: &Value,
    itineraries: &[PreparedItinerary],
) -> Vec<DriverWrite> {
    let present: std::collections::BTreeSet<&str> = itineraries
        .iter()
        .map(|i| i.transporter_id.as_str())
        .collect();
    let routes = route_summaries["rmsRouteSummaries"].as_array();
    let assigned: std::collections::BTreeSet<String> = routes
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
            vec![
                text(&person["initials"]).into(),
                list_text(&person["personType"]).into(),
            ],
        ));
    }
    drivers
}
/// Deletes what live route data's day holds of an itinerary that its read no longer does: stops
/// and tasks gone from it, unless none was found ahead of it, and breaks and unknown stops past
/// their count. Answers the rows deleted.
fn prune_itinerary(
    db: &Db,
    writes: Writes,
    publication: &str,
    itinerary: &PreparedItinerary,
) -> Result<usize> {
    let id = &itinerary.id;
    let mut deleted = 0;
    let changed = writes.changes().and_then(|changes| changes.of(id));
    if changed.is_none_or(|changed| changed.gone) {
        for gone in gone(itinerary)? {
            let held = params![publication, id, gone.kept];
            deleted += db.exec(&format!("DELETE {}", gone.from), held)?;
        }
    }
    let planned = itinerary.breaks.iter().filter(|b| b.planned).count();
    let taken = itinerary.breaks.len() - planned;
    deleted += db.exec(
        "DELETE FROM breaks WHERE publication_id=?1 AND itinerary_id=?2 \
         AND ordinal>=CASE planned WHEN 1 THEN ?4 ELSE ?3 END",
        params![publication, id, taken as i64, planned as i64],
    )?;
    deleted += db.exec(
        "DELETE FROM unknown_stops WHERE publication_id=?1 AND itinerary_id=?2 AND ordinal>=?3",
        params![publication, id, itinerary.unknown_stops.len() as i64],
    )?;
    Ok(deleted)
}
/// Deletes the itineraries live route data's day holds that its read no longer lists, with every
/// row and response of theirs. Answers the rows deleted.
fn prune_itineraries(db: &Db, publication: &str, listed: &[String]) -> Result<usize> {
    let listed = serde_json::to_string(listed)?;
    let mut deleted = 0;
    for table in [
        "itineraries",
        "stops",
        "tasks",
        "driver_days",
        "breaks",
        "unknown_stops",
    ] {
        deleted += db.exec(
            &format!(
                "DELETE FROM {table} WHERE publication_id=?1 \
                 AND itinerary_id NOT IN (SELECT value FROM json_each(?2))"
            ),
            params![publication, listed],
        )?;
    }
    deleted += db.exec(
        "DELETE FROM route_raw WHERE publication_id=?1 AND name LIKE 'itinerary:%' \
         AND substr(name,11) NOT IN (SELECT value FROM json_each(?2))",
        params![publication, listed],
    )?;
    Ok(deleted)
}
/// Empties live route data, inside the caller's transaction: every read, driver and address.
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
    format!("live:{day}")
}
/// Whether `job` is the one a stop queued to collect `day`, rather than one someone asked for by
/// the same key.
pub(super) fn stopped(job: &JobRow, day: &str) -> bool {
    job.actor_id.is_none() && job.idempotency_key == stopped_key(day)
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
