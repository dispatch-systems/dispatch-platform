//! The day's live reader owns the map. The index cannot keep a stopped reader, its
//! roster or its session alive. Only a kept poll replaces the roster.
mod cache;
mod shape;

use cache::ShiftCache;

use super::{reader::READER, settings};
use crate::api::types::{LiveRouteDetail, LiveRoutes, LiveStopDetails};
use dispatch_core::{
    Code, Error, Result, State,
    accounts::Context,
    collection::{browser::Pending, readers::Reading},
    db::{self, Store},
    ensure,
    foundation::{clock, config::Config},
    manifest::{LiveReader, Schedule},
    server::http::route::Dsp,
};
use dispatch_cortex::{
    self as cortex,
    discovery::Scope,
    routes::{self, Failure, Lists, Native, Request},
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::Mutex as AsyncMutex, time::timeout_at};

pub(crate) const SWITCH: &str = "live_route_data.map";
const DEADLINE: Duration = Duration::from_secs(12);
const CACHED_ROUTES: usize = 32;
/// Max `trId`s sent per `POST /operations/execution/api/tasks/trDetails` batch.
const TR_DETAILS_BATCH: usize = 100;
const NOT_FOUND: Code = Code::new("not_found");

#[derive(Default)]
pub(super) struct Day {
    latest: Mutex<Option<Arc<Roster>>>,
    // Also serializes the last request of one poll with the first of the next.
    turn: Arc<AsyncMutex<()>>,
    shift: Arc<ShiftCache>,
    snapshotting: AtomicBool,
}
static DAYS: Mutex<BTreeMap<String, Weak<Day>>> = Mutex::new(BTreeMap::new());

struct Roster {
    server: Weak<State>,
    request: Request,
    revision: i64,
    scope: Scope,
    started: i64,
    updated: i64,
    drivers: Vec<shape::Driver>,
    shown_with_vans: Mutex<Option<Vec<crate::api::types::LiveDriver>>>,
    cached: Mutex<VecDeque<Arc<LiveRouteDetail>>>,
    shift: Arc<ShiftCache>,
    turn: Arc<AsyncMutex<()>>,
    selected: AsyncMutex<Selected>,
}

#[derive(Default)]
struct Selected {
    native: Option<Native>,
}

pub(super) struct Publication {
    day: Arc<Day>,
    roster: Roster,
}

impl Publication {
    pub(super) fn prepare(
        reading: &Reading,
        day: &Arc<Day>,
        lists: &Lists,
        revision: i64,
        request: Request,
        native: Option<&Native>,
    ) -> Self {
        Self {
            day: day.clone(),
            roster: Roster {
                server: Arc::downgrade(&reading.state),
                request,
                revision,
                scope: lists.scope.clone(),
                started: lists.started_at,
                updated: lists.finished_at,
                drivers: shape::drivers(lists),
                shown_with_vans: Mutex::new(None),
                cached: Mutex::new(VecDeque::new()),
                shift: day.shift.clone(),
                turn: day.turn.clone(),
                selected: AsyncMutex::new(Selected {
                    native: native.map(Native::following),
                }),
            },
        }
    }

    pub(super) fn publish(self, dsp: &str) {
        self.day
            .shift
            .sync_shift(&self.roster.scope.date, self.roster.revision);
        let state = self.roster.server.upgrade();
        let mut days = DAYS.lock().expect("live days");
        days.retain(|_, day| day.strong_count() != 0);
        let mut latest = self.day.latest.lock().expect("live roster");
        if latest
            .as_ref()
            .is_none_or(|current| self.roster.updated > current.updated)
        {
            *latest = Some(Arc::new(self.roster));
            days.insert(dsp.to_owned(), Arc::downgrade(&self.day));
        }
        drop(latest);
        drop(days);
        if let Some(state) = state
            && !state.config.fixture
        {
            maybe_snapshot_totes(state, dsp.to_owned(), self.day);
        }
    }
}

fn demo(config: &Config) -> bool {
    config.fixture && config.fixture_url.is_none()
}

fn missing() -> Error {
    Error::new(NOT_FOUND, 404)
}

fn unavailable() -> Error {
    Error::new("live_routes_unavailable", 503)
}

/// Check the *current* day, station, provider, discovery identity and connection.
/// An old list cannot authorize a request after a switch, even after switching back on.
fn current(
    db: &Store,
    state: &State,
    dsp: &str,
    schedule: Schedule,
) -> Result<Option<Arc<Roster>>> {
    let day = DAYS
        .lock()
        .expect("live days")
        .get(dsp)
        .and_then(Weak::upgrade);
    let Some(day) = day else { return Ok(None) };
    let Some(roster) = day.latest.lock().expect("live roster").clone() else {
        return Ok(None);
    };
    let now = db::now();
    let zone = clock::zone(&roster.scope.timezone)?;
    let time = clock::local(&zone, now).time();
    if !std::ptr::eq(roster.server.as_ptr(), state)
        || !schedule.opens_on(clock::day(&zone, now).weekday())
        || !(schedule.start()..schedule.stop()).contains(&time)
        || now.saturating_sub(roster.updated) > schedule.apart().as_millis() as i64 + 30_000
        || db.readable_revision(dsp, cortex::PROVIDER)? != Some(roster.revision)
        || dispatch_routes::live_request(db, dsp)? != roster.request
    {
        return Ok(None);
    }
    for switch in [crate::PAGE, SWITCH, dispatch_routes::FEATURE.switch.id] {
        if db
            .feature_on_since(dsp, switch)?
            .is_some_and(|at| at > roster.started)
        {
            return Ok(None);
        }
    }
    Ok(Some(roster))
}

pub(crate) fn routes(db: &Store, state: &State, member: &Context) -> Result<LiveRoutes> {
    let dsp = &member.dsp.id;
    ensure(member.has(SWITCH), NOT_FOUND.as_str(), 404)?;
    let schedule = READER.schedule(db, dsp)?;
    let roster = match schedule {
        Some(schedule) => current(db, state, dsp, schedule)?,
        None => None,
    };
    let interval = match schedule {
        Some(schedule) => schedule.apart(),
        None => settings::collection(db, dsp)?.schedule()?.every(),
    };
    Ok(LiveRoutes {
        drivers: match &roster {
            Some(r) => r.shown(db, dsp)?,
            None => Vec::new(),
        },
        updated_at: roster.map(|r| r.updated),
        interval_seconds: interval.as_secs() as u32,
        timezone: member.dsp.timezone.clone(),
        fixture: demo(&db.config),
    })
}

/// Each caller proves membership independently, including waiters sharing an answer.
fn selected(db: &Store, state: &State, member: &Context, id: &str) -> Result<Arc<Roster>> {
    ensure(member.has(SWITCH), NOT_FOUND.as_str(), 404)?;
    let dsp = &member.dsp.id;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
    let roster = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
    ensure(roster.driver(id).is_some(), NOT_FOUND.as_str(), 404)?;
    Ok(roster)
}

/// The authorization gate can stop a read but does not return a roster. Keep
/// the replacement only when that very check admitted the same assignment.
struct Attempt {
    state: Arc<State>,
    access: Dsp,
    member: Context,
    id: String,
    roster: Arc<Roster>,
    replacement: OnceLock<Arc<Roster>>,
}

impl Attempt {
    fn check(&self, db: &Store) -> Result<()> {
        let member = self.access.revalidate(db, &self.member)?;
        let current = selected(db, &self.state, &member, &self.id)?;
        if Arc::ptr_eq(&current, &self.roster) {
            return Ok(());
        }
        if self.roster.same_assignment(&current, &self.id) {
            let _ = self.replacement.set(current);
        }
        Err(missing())
    }

    fn revalidate(self: Arc<Self>) -> Pending<'static, ()> {
        Box::pin(async move {
            let state = self.state.clone();
            state.read(move |db| self.check(db)).await
        })
    }
}

pub(crate) async fn detail(
    state: &Arc<State>,
    access: Dsp,
    member: Context,
    id: String,
) -> Result<Arc<LiveRouteDetail>> {
    let (server, who, asked) = (state.clone(), member.clone(), id.clone());
    let mut roster = state
        .read(move |db| selected(db, &server, &who, &asked))
        .await?;
    // Cached routes for the current poll answer concurrently without waiting behind
    // another viewer's in-flight Cortex fetch.
    if let Some(detail) = roster.cached(&id) {
        return Ok(detail);
    }
    let dsp = member.dsp.id.clone();
    let until = tokio::time::Instant::now() + DEADLINE;
    let _turn = timeout_at(until, roster.turn.clone().lock_owned())
        .await
        .map_err(|_| unavailable())?;
    // A poll may finish during admission or while the route is in flight. Stop
    // the old read, then use the new poll's reader and shared answer, keeping
    // the same turn and deadline. Only an equivalent assignment can continue.
    let answer = loop {
        let attempt = Arc::new(Attempt {
            state: state.clone(),
            access,
            member: member.clone(),
            id: id.clone(),
            roster: roster.clone(),
            replacement: OnceLock::new(),
        });
        let gate = attempt.clone();
        let check = move || gate.clone().revalidate();
        let answer = timeout_at(until, roster.open(&id, &check))
            .await
            .map_err(|_| unavailable())?;
        match attempt.replacement.get() {
            Some(next) if matches!(&answer, Err(error) if error.is(NOT_FOUND)) => {
                roster = next.clone();
            }
            _ => break answer,
        }
    };
    match answer {
        Err(error) if error.is(Code::CaptchaRequired) => {
            let (state, revision) = (state.clone(), roster.revision);
            // A caller going away must not cancel recording a person challenge.
            Err(tokio::spawn(
                async move { state.left_to_owner(&dsp, cortex::PROVIDER, revision).await },
            )
            .await
            .map_err(|_| unavailable())?)
        }
        answer => answer,
    }
}

/// On-demand tote bags, customer notes, and access codes for one stop on an opened route.
/// Answers straight from the shift cache when already captured (0 Cortex calls), and coalesces
/// concurrent clicks on an uncached stop behind a single Cortex `trDetails` POST.
pub(crate) async fn stop_details(
    state: &Arc<State>,
    access: Dsp,
    member: Context,
    id: String,
    stop_id: String,
) -> Result<LiveStopDetails> {
    let (server, who, asked) = (state.clone(), member.clone(), id.clone());
    let mut roster = state
        .read(move |db| selected(db, &server, &who, &asked))
        .await?;
    if roster.shift.route_stop_tasks(&id, &stop_id).is_none() {
        detail(state, access, member.clone(), id.clone()).await?;
        let (server, who, asked) = (state.clone(), member.clone(), id.clone());
        roster = state
            .read(move |db| selected(db, &server, &who, &asked))
            .await?;
    }
    let (rms_route_id, tasks) = roster
        .shift
        .route_stop_tasks(&id, &stop_id)
        .ok_or_else(missing)?;
    let missing_tasks = roster.shift.missing_queries(&tasks);
    if missing_tasks.is_empty() || demo(&state.config) {
        return Ok(roster.shift.stop_details(&stop_id, &tasks));
    }
    let Some(rms_route_id) = rms_route_id else {
        return Ok(roster.shift.stop_details(&stop_id, &tasks));
    };

    let dsp = member.dsp.id.clone();
    let until = tokio::time::Instant::now() + DEADLINE;
    let _turn = timeout_at(until, roster.turn.clone().lock_owned())
        .await
        .map_err(|_| unavailable())?;
    let answer = loop {
        let attempt = Arc::new(Attempt {
            state: state.clone(),
            access,
            member: member.clone(),
            id: id.clone(),
            roster: roster.clone(),
            replacement: OnceLock::new(),
        });
        let gate = attempt.clone();
        let check = move || gate.clone().revalidate();
        let answer = timeout_at(
            until,
            roster.fetch_stop_details(&id, &stop_id, &rms_route_id, &tasks, &check),
        )
        .await
        .map_err(|_| unavailable())?;
        match attempt.replacement.get() {
            Some(next) if matches!(&answer, Err(error) if error.is(NOT_FOUND)) => {
                roster = next.clone();
            }
            _ => break answer,
        }
    };
    match answer {
        Err(error) if error.is(Code::CaptchaRequired) => {
            let (state, revision) = (state.clone(), roster.revision);
            Err(tokio::spawn(
                async move { state.left_to_owner(&dsp, cortex::PROVIDER, revision).await },
            )
            .await
            .map_err(|_| unavailable())?)
        }
        answer => answer,
    }
}

/// Opportunistically captures tote labels and notes once per active route in the morning before
/// drivers deliver and Cortex clears `bagName`. Runs at most one route at a time, yields to
/// interactive clicks, pauses immediately on any throttle, and never opens a browser.
fn maybe_snapshot_totes(state: Arc<State>, dsp: String, day: Arc<Day>) {
    if day
        .snapshotting
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        return;
    }
    tokio::spawn(async move {
        struct Reset(Arc<Day>);
        impl Drop for Reset {
            fn drop(&mut self) {
                self.0.snapshotting.store(false, Ordering::Release);
            }
        }
        let _reset = Reset(day.clone());
        snapshot_day_totes(state, dsp, day).await;
    });
}

async fn snapshot_day_totes(state: Arc<State>, dsp: String, day: Arc<Day>) {
    loop {
        let roster = match day.latest.lock().expect("live roster").clone() {
            Some(r) => r,
            None => return,
        };
        let next_route = roster.drivers.iter().find_map(|d| {
            let in_progress = d.shown.total > 0 && d.shown.completed < d.shown.total;
            (in_progress && day.shift.needs_snapshot(d.id()))
                .then(|| (d.id().to_owned(), d.transporter.clone()))
        });
        let Some((route_id, transporter)) = next_route else {
            return;
        };
        let (srv, dsp_check, revision, req) = (
            state.clone(),
            dsp.clone(),
            roster.revision,
            roster.request.clone(),
        );
        let active = state
            .read(move |db| {
                let enabled = db.feature_enabled(&dsp_check, SWITCH)?;
                if !enabled {
                    return Ok(false);
                }
                let Some(schedule) = READER.schedule(db, &dsp_check)? else {
                    return Ok(false);
                };
                Ok(current(db, &srv, &dsp_check, schedule)?
                    .is_some_and(|r| r.revision == revision && r.request == req))
            })
            .await
            .unwrap_or(false);
        if !active {
            return;
        }
        // Only run background tote capture when the Cortex gate is healthy and idle.
        {
            let selected = roster.selected.lock().await;
            let Some(native) = selected.native.as_ref() else {
                return;
            };
            if native.gate_constrained(&roster.scope) {
                return;
            }
        }
        let turn = match day.turn.clone().try_lock_owned() {
            Ok(guard) => guard,
            Err(_) => {
                // Interactive request or poll is running; back off until a future poll.
                return;
            }
        };
        let outcome = snapshot_one_route(&state, &dsp, &roster, &route_id, &transporter).await;
        drop(turn);
        match outcome {
            SnapshotOutcome::Done => tokio::task::yield_now().await,
            SnapshotOutcome::Stop => return,
            SnapshotOutcome::Captcha => {
                let revision = roster.revision;
                let _ = state.left_to_owner(&dsp, cortex::PROVIDER, revision).await;
                return;
            }
        }
    }
}

enum SnapshotOutcome {
    Done,
    Stop,
    Captcha,
}

async fn snapshot_one_route(
    state: &Arc<State>,
    dsp: &str,
    roster: &Arc<Roster>,
    route_id: &str,
    transporter: &str,
) -> SnapshotOutcome {
    let (srv, dsp_id, revision, req) = (
        state.clone(),
        dsp.to_owned(),
        roster.revision,
        roster.request.clone(),
    );
    let check = move || -> Pending<'static, ()> {
        let (srv, dsp_id, req) = (srv.clone(), dsp_id.clone(), req.clone());
        Box::pin(async move {
            srv.read(move |db| {
                ensure(
                    db.feature_enabled(&dsp_id, SWITCH)?
                        && db.readable_revision(&dsp_id, cortex::PROVIDER)? == Some(revision)
                        && dispatch_routes::live_request(db, &dsp_id)? == req,
                    "live_routes_unavailable",
                    503,
                )
            })
            .await
        })
    };
    let mut selected = roster.selected.lock().await;
    let Some(native) = selected.native.as_mut() else {
        return SnapshotOutcome::Stop;
    };
    if native.gate_constrained(&roster.scope) {
        return SnapshotOutcome::Stop;
    }
    let capture = match native
        .read_one(&roster.scope, &check, route_id, transporter)
        .await
    {
        Ok(capture) => capture,
        Err(Failure::Stopped(err)) if err.is(Code::CaptchaRequired) => {
            selected.native = None;
            roster.clear_cache();
            return SnapshotOutcome::Captcha;
        }
        Err(Failure::Throttled(_)) => {
            state.readers_wake.notify_one();
            return SnapshotOutcome::Stop;
        }
        Err(_) => return SnapshotOutcome::Stop,
    };
    let at = db::now();
    let shift = roster.shift.clone();
    let shaped = match tokio::task::spawn_blocking(move || shape::detail(capture, at, &shift)).await
    {
        Ok(Ok(shaped)) => shaped,
        _ => return SnapshotOutcome::Stop,
    };
    roster.shift.remember_route(
        route_id,
        shaped.rms_route_id.clone(),
        shaped.stop_tasks.clone(),
    );
    let Some(rms_route_id) = shaped.rms_route_id else {
        roster.shift.mark_snapshotted(route_id);
        return SnapshotOutcome::Done;
    };
    // Collect all undelivered tasks on this route whose tote/notes have not been fetched yet.
    let undelivered: Vec<shape::StopTaskRef> = shaped
        .stop_tasks
        .values()
        .flatten()
        .filter(|t| !t.delivered)
        .cloned()
        .collect();
    let queries = roster.shift.missing_queries(&undelivered);
    let tracking_by_tr: HashMap<&str, &str> = undelivered
        .iter()
        .filter_map(|t| Some((t.tr_id.as_deref()?, t.tracking.as_deref()?)))
        .collect();
    for chunk in queries.chunks(TR_DETAILS_BATCH) {
        if native.gate_constrained(&roster.scope) {
            return SnapshotOutcome::Stop;
        }
        match native
            .read_task_details(&roster.scope, &check, &rms_route_id, chunk)
            .await
        {
            Ok(details) => {
                roster
                    .shift
                    .record_details(chunk, &details, &tracking_by_tr);
            }
            Err(Failure::Stopped(err)) if err.is(Code::CaptchaRequired) => {
                selected.native = None;
                roster.clear_cache();
                return SnapshotOutcome::Captcha;
            }
            Err(Failure::Throttled(_)) => {
                state.readers_wake.notify_one();
                return SnapshotOutcome::Stop;
            }
            Err(_) => {
                // Endpoint refused/unavailable on this route; mark snapshotted so we don't spin.
                roster.shift.mark_snapshotted(route_id);
                return SnapshotOutcome::Stop;
            }
        }
    }
    roster.shift.mark_snapshotted(route_id);
    SnapshotOutcome::Done
}

impl Roster {
    fn driver(&self, id: &str) -> Option<&shape::Driver> {
        self.drivers.iter().find(|driver| driver.id() == id)
    }

    fn same_assignment(&self, next: &Self, id: &str) -> bool {
        Arc::ptr_eq(&self.turn, &next.turn)
            && self.revision == next.revision
            && self.request == next.request
            && self.scope == next.scope
            && self
                .driver(id)
                .zip(next.driver(id))
                .is_some_and(|(old, new)| old.transporter == new.transporter)
    }

    fn shown(&self, db: &Store, dsp: &str) -> Result<Vec<crate::api::types::LiveDriver>> {
        if !shape::vans_available(db, dsp)? {
            return Ok(shape::without_vans(&self.drivers));
        }
        if let Some(cached) = self
            .shown_with_vans
            .lock()
            .expect("live shown")
            .as_ref()
            .cloned()
        {
            return Ok(cached);
        }
        let built = shape::shown(db, dsp, &self.drivers)?;
        *self.shown_with_vans.lock().expect("live shown") = Some(built.clone());
        Ok(built)
    }

    fn cached(&self, id: &str) -> Option<Arc<LiveRouteDetail>> {
        let mut cache = self.cached.lock().expect("live route cache");
        let index = cache.iter().position(|entry| entry.id == id)?;
        let detail = cache.remove(index)?;
        cache.push_back(detail.clone());
        Some(detail)
    }

    fn remember(&self, detail: Arc<LiveRouteDetail>) {
        let mut cache = self.cached.lock().expect("live route cache");
        if let Some(index) = cache.iter().position(|entry| entry.id == detail.id) {
            cache.remove(index);
        } else if cache.len() >= CACHED_ROUTES {
            cache.pop_front();
        }
        cache.push_back(detail);
    }

    fn update_cached_stop(&self, route_id: &str, stop_details: &LiveStopDetails) {
        let mut cache = self.cached.lock().expect("live route cache");
        if let Some(entry) = cache.iter_mut().find(|entry| entry.id == route_id) {
            *entry = Arc::new(ShiftCache::apply_stop_details(entry, stop_details));
        }
    }

    fn clear_cache(&self) {
        self.cached.lock().expect("live route cache").clear();
        self.shift.clear();
    }

    async fn open(&self, id: &str, check: &routes::Authority) -> Result<Arc<LiveRouteDetail>> {
        let mut selected = self.selected.lock().await;
        if let Some(detail) = self.cached(id) {
            check().await?;
            return Ok(detail);
        }
        let driver = self.driver(id).ok_or_else(missing)?;
        let server = self.server.upgrade().ok_or_else(missing)?;
        let capture = if demo(&server.config) {
            let request = self.request.clone();
            tokio::task::spawn_blocking(move || routes::fixture(&request))
                .await
                .map_err(|_| unavailable())??
                .itineraries
                .into_iter()
                .find(|i| i.id == id && i.transporter_id == driver.transporter)
                .ok_or_else(missing)?
        } else {
            let native = selected.native.as_mut().ok_or_else(unavailable)?;
            match native
                .read_one(&self.scope, check, id, &driver.transporter)
                .await
            {
                Ok(capture) => capture,
                Err(Failure::Stopped(error)) => {
                    if error.is(Code::CaptchaRequired) {
                        selected.native = None;
                        self.clear_cache();
                    }
                    return Err(error);
                }
                Err(Failure::Throttled(error)) => {
                    server.readers_wake.notify_one();
                    return Err(error);
                }
                Err(_) => return Err(unavailable()),
            }
        };
        let at = db::now();
        let shift = self.shift.clone();
        let shaped = tokio::task::spawn_blocking(move || shape::detail(capture, at, &shift))
            .await
            .map_err(|_| unavailable())??;
        check().await?;
        self.shift
            .remember_route(id, shaped.rms_route_id, shaped.stop_tasks);
        let detail = Arc::new(shaped.detail);
        self.remember(detail.clone());
        Ok(detail)
    }

    async fn fetch_stop_details(
        &self,
        route_id: &str,
        stop_id: &str,
        rms_route_id: &str,
        tasks: &[shape::StopTaskRef],
        check: &routes::Authority,
    ) -> Result<LiveStopDetails> {
        let mut selected = self.selected.lock().await;
        // Re-check after acquiring the lock: another viewer may have fetched this stop already.
        let missing_tasks = self.shift.missing_queries(tasks);
        if missing_tasks.is_empty() {
            check().await?;
            return Ok(self.shift.stop_details(stop_id, tasks));
        }
        let server = self.server.upgrade().ok_or_else(missing)?;
        let native = selected.native.as_mut().ok_or_else(unavailable)?;
        let details = match native
            .read_task_details(&self.scope, check, rms_route_id, &missing_tasks)
            .await
        {
            Ok(details) => details,
            Err(Failure::Stopped(error)) => {
                if error.is(Code::CaptchaRequired) {
                    selected.native = None;
                    self.clear_cache();
                }
                return Err(error);
            }
            Err(Failure::Throttled(error)) => {
                server.readers_wake.notify_one();
                return Err(error);
            }
            Err(_) => return Err(unavailable()),
        };
        check().await?;
        let tracking_by_tr: HashMap<&str, &str> = tasks
            .iter()
            .filter_map(|t| Some((t.tr_id.as_deref()?, t.tracking.as_deref()?)))
            .collect();
        self.shift
            .record_details(&missing_tasks, &details, &tracking_by_tr);
        let stop_details = self.shift.stop_details(stop_id, tasks);
        self.update_cached_stop(route_id, &stop_details);
        Ok(stop_details)
    }
}
