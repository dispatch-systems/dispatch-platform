//! The day's live reader owns the map. The index cannot keep a stopped reader, its
//! roster or its session alive. Only a kept poll replaces the roster.
mod cache;
pub(crate) mod gps;
pub(crate) mod overview;
mod retry;
mod shape;
pub(crate) mod updates;

use cache::{RouteTaskIndex, ShiftCache};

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
    collections::{BTreeMap, HashMap},
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, Notify},
    time::{Instant, timeout_at},
};

pub(crate) const SWITCH: &str = "live_route_data.map";
const DEADLINE: Duration = Duration::from_secs(12);
/// Tight per-request timeout for opportunistic background tote capture so it never stalls
/// an interactive click or live poll.
const BG_STEP_DEADLINE: Duration = Duration::from_secs(6);
const CACHED_ROUTES: usize = 32;
/// Max `trId`s sent per `POST /operations/execution/api/tasks/trDetails` batch.
const TR_DETAILS_BATCH: usize = 100;
const NOT_FOUND: Code = Code::new("not_found");

#[derive(Default)]
pub(super) struct Day {
    pub(super) traffic: routes::Traffic,
    latest: Mutex<Option<Arc<Roster>>>,
    // Also serializes the last request of one poll with the first of the next.
    turn: Arc<AsyncMutex<()>>,
    scan: Mutex<Scan>,
    interactive_waiters: Arc<AtomicUsize>,
    cancel_bg: Arc<Notify>,
}
static DAYS: Mutex<BTreeMap<String, Weak<Day>>> = Mutex::new(BTreeMap::new());

#[derive(Default)]
struct Scan {
    running: bool,
    requested: bool,
    next_fleet_read: Option<Instant>,
}

struct Roster {
    contributions: Option<std::path::PathBuf>,
    day: Weak<Day>,
    protection: Arc<retry::Protection>,
    server: Weak<State>,
    request: Request,
    revision: i64,
    scope: Scope,
    started: i64,
    updated: i64,
    drivers: Vec<shape::Driver>,
    gps: Mutex<gps::Positions>,
    locations: AsyncMutex<Option<Native>>,
    shown_with_vans: Mutex<Option<Vec<crate::api::types::LiveDriver>>>,
    before: HashMap<String, updates::Baseline>,
    cached: Mutex<updates::Details>,
    overview: Mutex<overview::Index>,
    /// Current-poll stop membership per opened itinerary (cleared on every poll refresh).
    route_tasks: Mutex<HashMap<String, Arc<RouteTaskIndex>>>,
    shift: Arc<ShiftCache>,
    turn: Arc<AsyncMutex<()>>,
    interactive_waiters: Arc<AtomicUsize>,
    cancel_bg: Arc<Notify>,
    selected: AsyncMutex<Selected>,
}

#[derive(Default)]
struct Selected {
    native: Option<Native>,
}

/// Signals background tote snapshots to yield/cancel while an interactive viewer needs `turn`.
struct InteractiveGuard {
    day: Weak<Day>,
    server: Weak<State>,
    dsp: String,
    waiters: Arc<AtomicUsize>,
}
impl InteractiveGuard {
    fn enter(roster: &Roster, dsp: &str) -> Self {
        roster.interactive_waiters.fetch_add(1, Ordering::AcqRel);
        roster.cancel_bg.notify_waiters();
        Self {
            waiters: roster.interactive_waiters.clone(),
            day: roster.day.clone(),
            server: roster.server.clone(),
            dsp: dsp.to_owned(),
        }
    }
}
impl Drop for InteractiveGuard {
    fn drop(&mut self) {
        if self.waiters.fetch_sub(1, Ordering::AcqRel) == 1
            && let (Some(day), Some(state)) = (self.day.upgrade(), self.server.upgrade())
            && !state.config.fixture
        {
            start_scan(state, self.dsp.clone(), day);
        }
    }
}

pub(super) struct Publication {
    day: Arc<Day>,
    fixes: Vec<shape::ListFixes>,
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
        let (drivers, fixes) = shape::drivers(lists);
        Self {
            day: day.clone(),
            fixes,
            roster: Roster {
                contributions: (!reading.state.config.fixture).then(|| {
                    use dispatch_core::foundation::crypto;
                    reading
                        .state
                        .config
                        .environment_root()
                        .join("route-map-input")
                        .join(crypto::sha(&reading.dsp))
                        .join(crypto::sha(&lists.scope.station))
                }),
                day: Arc::downgrade(day),
                protection: Arc::default(),
                server: Arc::downgrade(&reading.state),
                request,
                revision,
                scope: lists.scope.clone(),
                started: lists.started_at,
                updated: lists.finished_at,
                drivers,
                gps: Mutex::default(),
                locations: AsyncMutex::new(native.map(Native::following)),
                shown_with_vans: Mutex::new(None),
                before: HashMap::new(),
                cached: Mutex::default(),
                overview: Mutex::default(),
                route_tasks: Mutex::new(HashMap::new()),
                shift: Arc::default(),
                turn: day.turn.clone(),
                interactive_waiters: day.interactive_waiters.clone(),
                cancel_bg: day.cancel_bg.clone(),
                selected: AsyncMutex::new(Selected {
                    native: native.map(Native::following),
                }),
            },
        }
    }

    pub(super) fn publish(mut self, dsp: &str) -> dispatch_core::manifest::Counts {
        let mut counts = Vec::new();
        let state = self.roster.server.upgrade();
        let mut days = DAYS.lock().expect("live days");
        days.retain(|_, day| day.strong_count() != 0);
        let mut latest = self.day.latest.lock().expect("live roster");
        if latest
            .as_ref()
            .is_none_or(|current| self.roster.updated > current.updated)
        {
            if let Some(previous) = latest.as_ref() {
                self.roster.carry_shift(previous);
            }
            counts.extend(self.roster.publish_positions(self.fixes));
            *latest = Some(Arc::new(self.roster));
            days.insert(dsp.to_owned(), Arc::downgrade(&self.day));
        }
        drop(latest);
        drop(days);
        if let Some(state) = state {
            state.topics.notify(gps::FLEET, dsp);
            if !state.config.fixture {
                start_scan(state, dsp.to_owned(), self.day);
            }
        }
        counts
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

fn active_day(dsp: &str) -> Option<Arc<Day>> {
    DAYS.lock()
        .expect("live days")
        .get(dsp)
        .and_then(Weak::upgrade)
}

/// Check the *current* day, station, provider, discovery identity and connection.
/// An old list cannot authorize a request after a switch, even after switching back on.
fn current(
    db: &Store,
    state: &State,
    dsp: &str,
    schedule: Schedule,
) -> Result<Option<Arc<Roster>>> {
    let Some(day) = active_day(dsp) else {
        return Ok(None);
    };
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

pub(crate) fn routes(
    db: &Store,
    state: &State,
    member: &Context,
    demand: Option<Dsp>,
) -> Result<(LiveRoutes, Option<tokio::time::Instant>)> {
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
    let mut drivers = match &roster {
        Some(r) => r.shown(db, dsp)?,
        None => Vec::new(),
    };
    let (cursor, next) = match &roster {
        Some(r) => r.positions(db, member, demand, &mut drivers, interval),
        None => (String::new(), None),
    };
    Ok((
        LiveRoutes {
            cursor,
            drivers,
            updated_at: roster.map(|r| r.updated),
            interval_seconds: interval.as_secs() as u32,
            timezone: member.dsp.timezone.clone(),
            fixture: demo(&db.config),
            house_numbers_version: super::numbers::version(&state.config),
        },
        next,
    ))
}

/// Each caller revalidates session, membership and `View Maps` inside the read before
/// serving cached or freshly read route data.
fn selected(
    db: &Store,
    state: &State,
    access: Dsp,
    member: &Context,
    id: &str,
    assignment: Option<i64>,
) -> Result<Arc<Roster>> {
    let member = access.revalidate(db, member)?;
    ensure(member.has(SWITCH), NOT_FOUND.as_str(), 404)?;
    let dsp = &member.dsp.id;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
    let roster = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
    let driver = roster.driver(id).ok_or_else(missing)?;
    ensure(
        assignment.is_none_or(|at| driver.shown.assignment_at == at),
        NOT_FOUND.as_str(),
        404,
    )?;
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
        let current = selected(db, &self.state, self.access, &self.member, &self.id, None)?;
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
    assignment: Option<i64>,
    after: Option<&str>,
) -> Result<Arc<LiveRouteDetail>> {
    let (server, who, asked) = (state.clone(), member.clone(), id.clone());
    let mut roster = state
        .read(move |db| selected(db, &server, access, &who, &asked, assignment))
        .await?;
    // Cached routes for the current poll answer concurrently without waiting behind
    // another viewer's in-flight Cortex fetch.
    if let Some(detail) = roster.cached(&id) {
        return Ok(detail);
    }
    let dsp = member.dsp.id.clone();
    let until = tokio::time::Instant::now() + DEADLINE;
    let _interactive = InteractiveGuard::enter(&roster, &dsp);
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
        let answer = timeout_at(until, roster.open(&id, &check, until, after))
            .await
            .map_err(|_| unavailable())?;
        match attempt.replacement.get() {
            Some(next) if matches!(&answer, Err(error) if error.is(NOT_FOUND)) => {
                roster = next.clone();
            }
            _ => break answer,
        }
    };
    drop(_turn);
    drop(_interactive);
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
/// Stop membership is always scoped to the current poll's roster; sticky parcel details
/// answer straight from the shift cache when already captured (0 Cortex calls), and
/// concurrent clicks on an uncached stop coalesce behind a single Cortex `trDetails` POST.
pub(crate) async fn stop_details(
    state: &Arc<State>,
    access: Dsp,
    member: Context,
    id: String,
    stop_id: String,
    assignment: Option<i64>,
) -> Result<LiveStopDetails> {
    let (server, who, asked) = (state.clone(), member.clone(), id.clone());
    let mut roster = state
        .read(move |db| selected(db, &server, access, &who, &asked, assignment))
        .await?;
    if !roster.has_route_index(&id) {
        detail(state, access, member.clone(), id.clone(), assignment, None).await?;
        let (server, who, asked) = (state.clone(), member.clone(), id.clone());
        roster = state
            .read(move |db| selected(db, &server, access, &who, &asked, assignment))
            .await?;
    }
    let (rms_route_id, tasks) = roster.route_stop_tasks(&id, &stop_id).ok_or_else(missing)?;
    let missing_tasks = roster.shift.missing_queries(&tasks);
    if missing_tasks.is_empty() || demo(&state.config) || rms_route_id.is_none() {
        return Ok(roster.shift.stop_details(&stop_id, &tasks));
    }

    let dsp = member.dsp.id.clone();
    let until = tokio::time::Instant::now() + DEADLINE;
    let _interactive = InteractiveGuard::enter(&roster, &dsp);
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
        let answer = timeout_at(until, async {
            if !roster.has_route_index(&id) {
                roster.open(&id, &check, until, None).await?;
            }
            let (rms_route_id, tasks) =
                roster.route_stop_tasks(&id, &stop_id).ok_or_else(missing)?;
            let Some(rms_route_id) = rms_route_id else {
                check().await?;
                return Ok(roster.shift.stop_details(&stop_id, &tasks));
            };
            roster
                .fetch_stop_details(&id, &stop_id, &rms_route_id, &tasks, &check, until)
                .await
        })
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

/// One worker prepares both fleet views and captures tote labels before
/// Cortex clears them. Both yield to interactive opens and account cooldown.
fn start_scan(state: Arc<State>, dsp: String, day: Arc<Day>) {
    let mut scan = day.scan.lock().expect("background scan");
    if scan.running {
        scan.requested = true;
        return;
    }
    scan.running = true;
    drop(scan);
    tokio::spawn(async move {
        // Local fixtures serve explicit requests only. The scheduled reader
        // also prepares the fleet and captures totes without a viewer.
        let scheduled = !state.config.fixture;
        loop {
            scan_routes(&state, &dsp, &day, scheduled).await;
            let mut scan = day.scan.lock().expect("background scan");
            if !std::mem::take(&mut scan.requested) {
                scan.running = false;
                return;
            }
        }
    });
}

fn bg_authorized(
    db: &Store,
    state: &State,
    dsp: &str,
    roster: &Arc<Roster>,
    route_id: &str,
    transporter: &str,
) -> Result<()> {
    ensure(
        crate::enabled(db, dsp)? && db.feature_enabled(dsp, SWITCH)?,
        "live_routes_unavailable",
        503,
    )?;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(unavailable)?;
    let cur = current(db, state, dsp, schedule)?.ok_or_else(unavailable)?;
    let same_route = cur
        .driver(route_id)
        .zip(roster.driver(route_id))
        .is_some_and(|(now, old)| {
            now.transporter == transporter && Arc::ptr_eq(&now.enrichment, &old.enrichment)
        });
    ensure(same_route, "live_routes_unavailable", 503)
}

async fn scan_routes(state: &Arc<State>, dsp: &str, day: &Arc<Day>, scheduled: bool) {
    loop {
        if day.interactive_waiters.load(Ordering::Acquire) > 0 {
            return;
        }
        let roster = match day.latest.lock().expect("live roster").clone() {
            Some(r) => r,
            None => return,
        };
        // One queue per DSP. Finish filling the map before spending turns
        // on optional parcel enrichment. No turn is held during pacing.
        let next = day.scan.lock().expect("background scan").next_fleet_read;
        let work =
            roster
                .overview
                .lock()
                .expect("stop overview")
                .work(&roster.drivers, next, scheduled);
        let (driver, demand) = match work {
            Some(overview::Work::Wait(at)) => {
                tokio::time::sleep_until(at).await;
                continue;
            }
            Some(overview::Work::Read(driver, demand)) => (driver, Some(demand)),
            None => {
                if !scheduled || !roster.shift.has_room() {
                    return;
                }
                // A failed itinerary is also unavailable to tote capture.
                // Leave its existing enrichment plan intact for the next pass.
                let index = roster.overview.lock().expect("stop overview");
                let now = Instant::now();
                let Some(driver) = roster.drivers.iter().find(|d| {
                    d.shown.total > d.shown.completed
                        && !index.backing_off(d.id(), now)
                        && d.enrichment.due(d.readiness)
                }) else {
                    return;
                };
                (driver, None)
            }
        };
        // Keep the turn through recording each answer. Foreground requests
        // interrupt the network step and the final waiter restarts the scan.
        let Ok(turn) = day.turn.try_lock() else {
            return;
        };
        let filling = demand.is_some();
        let outcome = snapshot_one_route(state, dsp, day, &roster, driver, demand).await;
        if filling {
            // Admission can take longer than the gap. Count from completion,
            // even if a new poll replaces the roster or a click interrupts us.
            day.scan.lock().expect("background scan").next_fleet_read =
                Some(Instant::now() + overview::SPACING);
        }
        // A partial run can still have captured several successful batches.
        roster.hydrate_cached_route(driver.id());
        match outcome {
            SnapshotOutcome::Done => {
                driver.enrichment.complete();
            }
            SnapshotOutcome::Recorded => {}
            SnapshotOutcome::Defer => {
                // A failed map refresh must not reset the tote plan.
                if !filling {
                    driver.enrichment.defer();
                }
            }
            SnapshotOutcome::Stop => return,
            SnapshotOutcome::Captcha => {
                let revision = roster.revision;
                drop(turn);
                let _ = state.left_to_owner(dsp, cortex::PROVIDER, revision).await;
                return;
            }
        }
        drop(turn);
        tokio::task::yield_now().await;
    }
}

enum SnapshotOutcome {
    Done,
    Recorded,
    Defer,
    Stop,
    Captcha,
}

enum BgStep<T> {
    Ready(T),
    Cancelled,
    TimedOut,
}

async fn bg_step<T, F>(day: &Day, deadline: Instant, fut: F) -> BgStep<T>
where
    F: std::future::Future<Output = T>,
{
    let notified = day.cancel_bg.notified();
    if day.interactive_waiters.load(Ordering::Acquire) > 0 {
        return BgStep::Cancelled;
    }
    tokio::select! {
        biased;
        _ = notified => BgStep::Cancelled,
        res = timeout_at(deadline, fut) => match res {
            Ok(value) => BgStep::Ready(value),
            Err(_) => BgStep::TimedOut,
        },
    }
}

async fn snapshot_one_route(
    state: &Arc<State>,
    dsp: &str,
    day: &Arc<Day>,
    roster: &Arc<Roster>,
    driver: &shape::Driver,
    demand: Option<overview::Demand>,
) -> SnapshotOutcome {
    let filling = demand.is_some();
    let viewer = match demand {
        Some(overview::Demand::Viewed(viewer)) => Some(viewer),
        Some(overview::Demand::Scheduled) | None => None,
    };
    let route_id = driver.id();
    let transporter = driver.transporter.as_str();
    let check = {
        let srv = state.clone();
        let dsp_id = dsp.to_owned();
        let roster = roster.clone();
        let route_id = route_id.to_owned();
        let transporter = transporter.to_owned();
        move || -> Pending<'static, ()> {
            let (srv, dsp_id, roster, route_id, transporter) = (
                srv.clone(),
                dsp_id.clone(),
                roster.clone(),
                route_id.clone(),
                transporter.clone(),
            );
            let viewer = viewer.clone();
            Box::pin(async move {
                let state = srv.clone();
                srv.read(move |db| {
                    if let Some(viewer) = viewer {
                        viewer.check(db, &dsp_id)?;
                    }
                    bg_authorized(db, &state, &dsp_id, &roster, &route_id, &transporter)
                })
                .await
            })
        }
    };

    if check().await.is_err() || day.interactive_waiters.load(Ordering::Acquire) > 0 {
        return SnapshotOutcome::Stop;
    }

    // Reuse an interactive read of this poll, and let an interactive open reuse our read.
    if !filling && let Some(tasks) = driver.enrichment.remaining(&roster.shift) {
        return snapshot_batches(state, day, roster, driver, tasks, &check).await;
    }
    if !filling && roster.has_route_index(route_id) {
        // A missing RMS identifier needs a future itinerary, not a guess.
        return SnapshotOutcome::Defer;
    }
    let capture = {
        let mut selected = roster.selected.lock().await;
        let Some(native) = selected.native.as_mut() else {
            return SnapshotOutcome::Stop;
        };
        if native.gate_constrained(&roster.scope) {
            return SnapshotOutcome::Stop;
        }
        let until = Instant::now() + BG_STEP_DEADLINE;
        let res = match bg_step(
            day,
            until,
            roster.protection.itineraries.run(
                &driver.enrichment,
                native.read_one(&roster.scope, &check, route_id, transporter, until),
            ),
        )
        .await
        {
            BgStep::Ready(res) => res,
            BgStep::Cancelled => return SnapshotOutcome::Stop,
            BgStep::TimedOut => return SnapshotOutcome::Defer,
        };
        match res {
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
            Err(Failure::Stopped(_)) => return SnapshotOutcome::Stop,
            Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                selected.native = None;
                return SnapshotOutcome::Stop;
            }
            Err(_) => return SnapshotOutcome::Defer,
        }
    };

    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    let at = db::now();
    let shift = roster.shift.clone();
    let shaped = match tokio::task::spawn_blocking(move || shape::detail(capture, at, &shift)).await
    {
        Ok(Ok(shaped)) => shaped,
        _ => return SnapshotOutcome::Defer,
    };
    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    let detail = roster.remember(shaped, updates::Read::Background);
    // A poll can finish during the native read. Carry only the map projection
    // into the latest roster and only if this load survived every intervening poll.
    if let Some(current) = day.latest.lock().expect("live roster").as_ref()
        && !Arc::ptr_eq(current, roster)
        && let Some(now) = current.driver(route_id)
    {
        current
            .overview
            .lock()
            .expect("stop overview")
            .forward(&detail, driver, now);
    }
    if filling {
        return SnapshotOutcome::Recorded;
    }
    let Some(tasks) = driver.enrichment.remaining(&roster.shift) else {
        // remember recorded either completion or an ID retry.
        return SnapshotOutcome::Recorded;
    };
    snapshot_batches(state, day, roster, driver, tasks, &check).await
}

fn batches(
    queries: &[routes::TaskDetailQuery],
) -> impl Iterator<Item = &[routes::TaskDetailQuery]> {
    queries
        .chunk_by(|a, b| a.task_type == b.task_type)
        .flat_map(|tasks| tasks.chunks(TR_DETAILS_BATCH))
}

async fn snapshot_batches(
    state: &Arc<State>,
    day: &Day,
    roster: &Roster,
    driver: &shape::Driver,
    (rms_route_id, undelivered): cache::Work,
    check: &routes::Authority,
) -> SnapshotOutcome {
    let mut complete = true;
    let queries = roster.shift.missing_queries(&undelivered);
    let tracking_by_tr: HashMap<&str, &str> = undelivered
        .iter()
        .filter_map(|t| Some((t.query.as_ref()?.tr_id.as_str(), t.tracking.as_deref()?)))
        .collect();
    for chunk in batches(&queries) {
        if day.interactive_waiters.load(Ordering::Acquire) > 0 || check().await.is_err() {
            return SnapshotOutcome::Stop;
        }
        let details = {
            let mut selected = roster.selected.lock().await;
            let Some(native) = selected.native.as_mut() else {
                return SnapshotOutcome::Stop;
            };
            if native.gate_constrained(&roster.scope) {
                return SnapshotOutcome::Stop;
            }
            let until = Instant::now() + BG_STEP_DEADLINE;
            let res = match bg_step(
                day,
                until,
                roster.protection.tasks.run(
                    &driver.enrichment,
                    native.read_task_details(&roster.scope, check, &rms_route_id, chunk, until),
                ),
            )
            .await
            {
                BgStep::Ready(res) => res,
                BgStep::Cancelled => return SnapshotOutcome::Stop,
                BgStep::TimedOut => return SnapshotOutcome::Defer,
            };
            match res {
                Ok(details) => details,
                Err(Failure::Stopped(err)) if err.is(Code::CaptchaRequired) => {
                    selected.native = None;
                    roster.clear_cache();
                    return SnapshotOutcome::Captcha;
                }
                Err(Failure::Stopped(_)) => return SnapshotOutcome::Stop,
                Err(Failure::Throttled(_)) => {
                    state.readers_wake.notify_one();
                    return SnapshotOutcome::Stop;
                }
                Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                    selected.native = None;
                    return SnapshotOutcome::Stop;
                }
                Err(_) => return SnapshotOutcome::Defer,
            }
        };
        if check().await.is_err() {
            return SnapshotOutcome::Stop;
        }
        complete &= roster
            .shift
            .record_details(chunk, &details, &tracking_by_tr);
        tokio::task::yield_now().await;
    }
    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    if !complete || !roster.shift.confirmed(&undelivered) {
        return SnapshotOutcome::Defer;
    }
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
                .is_some_and(|(old, new)| {
                    old.transporter == new.transporter
                        && old.shown.assignment_at == new.shown.assignment_at
                })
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
        self.cached.lock().expect("live route cache").open(id)
    }

    fn remember(
        &self,
        shaped: shape::ShapedDetail,
        read: updates::Read<'_>,
    ) -> Arc<LiveRouteDetail> {
        if let Some(folder) = &self.contributions {
            super::contributions::offer(folder, &self.scope.date, shaped.capture);
        }
        let detail = Arc::new(shaped.detail);
        if let Some(driver) = self.driver(&detail.id) {
            self.overview
                .lock()
                .expect("stop overview")
                .remember(&detail, driver.shown.assignment_at);
        }
        let itinerary_id = &detail.id;
        let route = Arc::new(RouteTaskIndex {
            rms_route_id: shaped.rms_route_id,
            stops: shaped.stop_tasks,
        });
        self.shift.inspected(&route);
        let first = self
            .route_tasks
            .lock()
            .expect("live route tasks")
            .insert(itinerary_id.clone(), route.clone())
            .is_none();
        // The newest full read supersedes a partial plan, including equal-size rescues.
        if let Some(driver) = self.driver(itinerary_id)
            && let Some((rms, tasks)) = self.pending_tasks(itinerary_id)
        {
            driver
                .enrichment
                .remember(rms, tasks, driver.readiness, &self.shift);
        }
        self.cache_detail(&detail, route, read, first);
        detail
    }

    fn pending_tasks(&self, id: &str) -> Option<(Option<String>, Vec<shape::StopTaskRef>)> {
        let index = self.route_tasks.lock().expect("live route tasks");
        let route = index.get(id)?;
        let tasks = || route.stops.values().flatten();
        // A pickup and a delivery can have the same trId. Prefer the delivery for
        // early tote capture. A pickup's own notes are still available on demand.
        let drops: std::collections::HashSet<_> = tasks()
            .filter_map(|t| t.query.as_ref())
            .filter(|q| q.task_type == "DROP_OFF")
            .map(|q| &q.tr_id)
            .collect();
        let pending = tasks()
            .filter(|t| {
                !t.delivered
                    && t.query
                        .as_ref()
                        .is_some_and(|q| q.task_type != "PICK_UP" || !drops.contains(&q.tr_id))
            })
            .cloned()
            .collect();
        Some((route.rms_route_id.clone(), pending))
    }

    fn has_route_index(&self, itinerary_id: &str) -> bool {
        self.route_tasks
            .lock()
            .expect("live route tasks")
            .contains_key(itinerary_id)
    }

    fn route_stop_tasks(
        &self,
        itinerary_id: &str,
        stop_id: &str,
    ) -> Option<(Option<String>, Vec<shape::StopTaskRef>)> {
        let guard = self.route_tasks.lock().expect("live route tasks");
        let route = guard.get(itinerary_id)?;
        let tasks = route.stops.get(stop_id)?;
        Some((route.rms_route_id.clone(), tasks.clone()))
    }

    fn hydrate_cached_route(&self, id: &str) {
        let index = self.route_tasks.lock().expect("live route tasks");
        let mut cached = self.cached.lock().expect("live route cache");
        if let Some(route) = index.get(id)
            && let Some(detail) = cached.detail_mut(id)
        {
            let detail = Arc::make_mut(detail);
            let mut changed = false;
            for stop in &mut detail.stops {
                if let Some(tasks) = route.stops.get(&stop.id) {
                    let extras = self.shift.stop_details(&stop.id, tasks);
                    changed |= ShiftCache::fill_stop(stop, &extras);
                }
            }
            if changed {
                detail.cursor = dispatch_core::foundation::crypto::id("route").unwrap_or_default();
            }
        }
    }

    fn update_cached_stop(&self, route_id: &str, stop_details: &LiveStopDetails) {
        let mut cache = self.cached.lock().expect("live route cache");
        if let Some(entry) = cache.detail_mut(route_id)
            && let Some(stop) = Arc::make_mut(entry)
                .stops
                .iter_mut()
                .find(|s| s.id == stop_details.stop_id)
            && ShiftCache::fill_stop(stop, stop_details)
        {
            Arc::make_mut(entry).cursor =
                dispatch_core::foundation::crypto::id("route").unwrap_or_default();
        }
    }

    fn clear_cache(&self) {
        *self.overview.lock().expect("stop overview") = Default::default();
        *self.cached.lock().expect("live route cache") = Default::default();
        self.route_tasks.lock().expect("live route tasks").clear();
        self.shift.clear();
    }

    async fn open(
        &self,
        id: &str,
        check: &routes::Authority,
        until: Instant,
        after: Option<&str>,
    ) -> Result<Arc<LiveRouteDetail>> {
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
            match self
                .protection
                .itineraries
                .run(
                    &driver.enrichment,
                    native.read_one(&self.scope, check, id, &driver.transporter, until),
                )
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
                Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                    selected.native = None;
                    return Err(unavailable());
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
        Ok(self.remember(shaped, updates::Read::Opened(after)))
    }

    async fn fetch_stop_details(
        &self,
        route_id: &str,
        stop_id: &str,
        rms_route_id: &str,
        tasks: &[shape::StopTaskRef],
        check: &routes::Authority,
        until: Instant,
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
        let tracking_by_tr: HashMap<&str, &str> = tasks
            .iter()
            .filter_map(|t| Some((t.query.as_ref()?.tr_id.as_str(), t.tracking.as_deref()?)))
            .collect();
        let mut overflow = None;
        for chunk in batches(&missing_tasks) {
            let driver = self.driver(route_id).ok_or_else(missing)?;
            let details = match self
                .protection
                .tasks
                .run(
                    &driver.enrichment,
                    native.read_task_details(&self.scope, check, rms_route_id, chunk, until),
                )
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
                Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                    selected.native = None;
                    return Err(unavailable());
                }
                Err(_) => return Err(unavailable()),
            };
            check().await?;
            self.shift
                .record_stop_batch(chunk, &details, &tracking_by_tr, &mut overflow);
        }
        let stop_details = self
            .shift
            .stop_with_overflow(stop_id, tasks, overflow.as_ref());
        self.update_cached_stop(route_id, &stop_details);
        Ok(stop_details)
    }
}
