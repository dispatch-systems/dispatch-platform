//! The day's live reader owns the map. The index cannot keep a stopped reader, its
//! roster or its session alive. Only a kept poll replaces the roster.
mod shape;

use super::{reader::READER, settings};
use crate::api::types::{LiveRouteDetail, LiveRoutes};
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
    collections::{BTreeMap, VecDeque},
    sync::{Arc, Mutex, OnceLock, Weak},
    time::Duration,
};
use tokio::{sync::Mutex as AsyncMutex, time::timeout_at};

pub(crate) const SWITCH: &str = "live_route_data.map";
const DEADLINE: Duration = Duration::from_secs(12);
const CACHED_ROUTES: usize = 32;
const NOT_FOUND: Code = Code::new("not_found");

#[derive(Default)]
pub(super) struct Day {
    latest: Mutex<Option<Arc<Roster>>>,
    // Also serializes the last request of one poll with the first of the next.
    turn: Arc<AsyncMutex<()>>,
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
                turn: day.turn.clone(),
                selected: AsyncMutex::new(Selected {
                    native: native.map(Native::following),
                }),
            },
        }
    }

    pub(super) fn publish(self, dsp: &str) {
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

    fn clear_cache(&self) {
        self.cached.lock().expect("live route cache").clear();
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
        let detail = tokio::task::spawn_blocking(move || shape::detail(capture, at))
            .await
            .map_err(|_| unavailable())??;
        check().await?;
        let detail = Arc::new(detail);
        self.remember(detail.clone());
        Ok(detail)
    }
}
