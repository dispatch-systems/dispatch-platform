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
    collections::BTreeMap,
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::{sync::Mutex as AsyncMutex, time::timeout_at};

pub(crate) const SWITCH: &str = "live_route_data.map";
const DEADLINE: Duration = Duration::from_secs(12);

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
    turn: Arc<AsyncMutex<()>>,
    selected: AsyncMutex<Selected>,
}

#[derive(Default)]
struct Selected {
    native: Option<Native>,
    detail: Option<Arc<LiveRouteDetail>>,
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
                turn: day.turn.clone(),
                selected: AsyncMutex::new(Selected {
                    native: native.map(Native::following),
                    detail: None,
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
    Error::new("not_found", 404)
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
    for switch in [
        crate::FEATURE.switch.id,
        SWITCH,
        dispatch_routes::FEATURE.switch.id,
    ] {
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
    ensure(member.has(SWITCH), "not_found", 404)?;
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
            Some(r) => shape::shown(db, dsp, &r.drivers)?,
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
    ensure(member.has(SWITCH), "not_found", 404)?;
    let dsp = &member.dsp.id;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
    let roster = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
    ensure(
        roster.drivers.iter().any(|d| d.id() == id),
        "not_found",
        404,
    )?;
    Ok(roster)
}

pub(crate) async fn detail(
    state: &Arc<State>,
    access: Dsp,
    member: Context,
    id: String,
) -> Result<Arc<LiveRouteDetail>> {
    let (server, who, asked) = (state.clone(), member.clone(), id.clone());
    let roster = state
        .read(move |db| selected(db, &server, &who, &asked))
        .await?;
    let dsp = member.dsp.id.clone();
    let check = {
        let (server, expected, id) = (state.clone(), roster.clone(), id.clone());
        move || -> Pending<'static, ()> {
            let (state, expected, id, member) =
                (server.clone(), expected.clone(), id.clone(), member.clone());
            let server = state.clone();
            Box::pin(async move {
                state
                    .read(move |db| {
                        let member = access.revalidate(db, &member)?;
                        let current = selected(db, &server, &member, &id)?;
                        ensure(Arc::ptr_eq(&current, &expected), "not_found", 404)
                    })
                    .await
            })
        }
    };
    let until = tokio::time::Instant::now() + DEADLINE;
    let _turn = timeout_at(until, roster.turn.lock())
        .await
        .map_err(|_| unavailable())?;
    let answer = timeout_at(until, roster.open(&id, &check))
        .await
        .map_err(|_| unavailable())?;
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
    async fn open(&self, id: &str, check: &routes::Authority) -> Result<Arc<LiveRouteDetail>> {
        let mut selected = self.selected.lock().await;
        if let Some(detail) = &selected.detail
            && detail.id == id
        {
            check().await?;
            return Ok(detail.clone());
        }
        let driver = self
            .drivers
            .iter()
            .find(|d| d.id() == id)
            .ok_or_else(missing)?;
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
                        selected.detail = None;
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
        selected.detail = Some(detail.clone());
        Ok(detail)
    }
}
