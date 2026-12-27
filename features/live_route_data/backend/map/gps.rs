//! Demand comes from authenticated map reads. A DSP has one current set of samples,
//! independent of the itinerary cache. No viewer owns a permanent background task.
use super::{READER, Roster, current, missing, routes, shape, unavailable};
use crate::api::types::{LiveDriver, LivePoint, LivePosition, LiveUpdates};
use dispatch_core::{
    Code, Result, State,
    accounts::Context,
    db::{self, Store},
    manifest::LiveReader,
    server::{http::route::Dsp, live::Topic},
};
use dispatch_cortex::{
    self as cortex,
    routes::{self as source, Failure},
};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, timeout};

pub(crate) const FLEET: Topic = Topic("live_route_data");
const INTERVAL: Duration = Duration::from_secs(30);
const LIFETIME_MS: i64 = 300_000;
const SKEW_MS: i64 = 10_000;

#[derive(Clone)]
struct Sample {
    point: LivePoint,
    at: i64,
}

#[derive(Default)]
pub(super) struct Positions {
    last: Option<Instant>,
    revision: u64,
    // Itinerary IDs never leave the current assignment. No trail is retained.
    samples: HashMap<String, Sample>,
}

impl Positions {
    fn expire(&mut self, now: i64) {
        let count = self.samples.len();
        self.samples
            .retain(|_, sample| now.saturating_sub(sample.at) < LIFETIME_MS);
        if self.samples.len() != count {
            self.revision += 1;
        }
    }

    fn merge(
        &mut self,
        scope: &cortex::discovery::Scope,
        drivers: &[shape::Driver],
        body: &Value,
        now: i64,
    ) -> bool {
        if !shape::matches_scope(body, scope) {
            return false;
        }
        let by_driver = shape::unique(&body["transportersLocation"], "transporterId");
        let mut changed = false;
        for driver in drivers {
            let Some(Some(row)) = by_driver.get(driver.transporter.as_str()) else {
                continue;
            };
            let Some(at) = row["epochTimestamp"].as_i64() else {
                continue;
            };
            if !shape::matches_scope(row, scope)
                || at > now + SKEW_MS
                || at <= now - LIFETIME_MS
                || self.samples.get(driver.id()).is_some_and(|p| p.at >= at)
            {
                continue;
            }
            let geo = &row["geocode"];
            if let (Some(lat), Some(lon)) = (geo["latitude"].as_f64(), geo["longitude"].as_f64())
                && let Some(point) = LivePoint::at(lat, lon)
            {
                self.samples
                    .insert(driver.id().to_owned(), Sample { point, at });
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
        }
        changed
    }
}

impl Roster {
    // List polls never keep positions from another station, connection or assignment.
    pub(super) fn carry_positions(&self, previous: &Roster) {
        if self.scope != previous.scope
            || self.request != previous.request
            || self.revision != previous.revision
        {
            return;
        }
        let old = previous.gps.lock().expect("previous GPS");
        let mut gps = self.gps.lock().expect("live GPS");
        gps.last = old.last;
        for (id, sample) in &old.samples {
            if self.same_assignment(previous, id) {
                gps.samples.insert(id.clone(), sample.clone());
            }
        }
    }

    pub(super) fn positions(
        self: &Arc<Self>,
        db: &Store,
        member: &Context,
        demand: Option<Dsp>,
        drivers: &mut [LiveDriver],
        interval: Duration,
    ) -> (String, Option<Instant>) {
        let mut gps = self.gps.lock().expect("live GPS");
        let now = db::now();
        gps.expire(now);
        for driver in drivers.iter_mut() {
            if let Some(sample) = gps.samples.get(&driver.id) {
                driver.position = Some(sample.point.clone());
                driver.position_at = Some(sample.at);
            }
        }
        let vans = drivers.iter().any(|d| d.van.is_some());
        let cursor = format!(
            "{}.{}.{}:{}",
            self.updated,
            interval.as_secs(),
            vans,
            gps.revision
        );
        if drivers.is_empty() || super::demo(&db.config) {
            return (cursor, None);
        }
        let cadence = INTERVAL.max(source::pace(&db.config, &self.scope.provider));
        let start = Instant::now();
        let mut due = gps.last.map_or(start, |t| t + cadence);
        if due <= start
            && let Some(access) = demand
        {
            gps.last = Some(start);
            due = start + cadence;
            let roster = self.clone();
            let who = member.clone();
            tokio::spawn(async move { roster.refresh(access, who).await });
        }
        let remaining = gps
            .samples
            .values()
            .map(|s| (s.at + LIFETIME_MS - now) as u64)
            .min();
        if let Some(ms) = remaining {
            due = due.min(start + Duration::from_millis(ms));
        }
        (cursor, Some(due))
    }

    fn authorized(
        self: &Arc<Self>,
        db: &Store,
        state: &State,
        access: Dsp,
        member: &Context,
    ) -> Result<()> {
        let member = access.revalidate(db, member)?;
        let dsp = &member.dsp.id;
        let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
        let active = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
        if !member.has(super::SWITCH) || !Arc::ptr_eq(&active, self) {
            return Err(missing());
        }
        Ok(())
    }

    async fn refresh(self: Arc<Self>, access: Dsp, member: Context) {
        let Some(state) = self.server.upgrade() else {
            return;
        };
        let mut unique = HashSet::new();
        let ids: Vec<_> = self
            .drivers
            .iter()
            .map(|d| &d.transporter)
            .filter(|id| source::token(id, 64) && unique.insert(id.as_str()))
            .cloned()
            .collect();
        if ids.is_empty() {
            return;
        }
        let dsp = member.dsp.id.clone();
        let check = {
            let (state, roster, member) = (state.clone(), self.clone(), member.clone());
            move || -> dispatch_core::collection::browser::Pending<'static, ()> {
                let (state, roster, member) = (state.clone(), roster.clone(), member.clone());
                Box::pin(async move {
                    let server = state.clone();
                    state
                        .read(move |db| roster.authorized(db, &server, access, &member))
                        .await
                })
            }
        };
        let mut reader = self.locations.lock().await;
        let Some(native) = reader.as_mut() else {
            return;
        };
        let outcome = timeout(
            super::DEADLINE,
            native.read_locations(&self.scope, &check, &ids),
        )
        .await;
        drop(reader);
        match outcome {
            Ok(Ok(body)) => {
                let server = state.clone();
                let changed = state
                    .read(move |db| {
                        self.authorized(db, &server, access, &member)?;
                        Ok(self.gps.lock().expect("live GPS").merge(
                            &self.scope,
                            &self.drivers,
                            &body,
                            db::now(),
                        ))
                    })
                    .await;
                if matches!(changed, Ok(true)) {
                    state.topics.notify(FLEET, &dsp);
                }
            }
            Ok(Err(Failure::Stopped(error))) if error.is(Code::CaptchaRequired) => {
                let _ = state
                    .left_to_owner(&dsp, cortex::PROVIDER, self.revision)
                    .await;
                state.topics.notify(FLEET, &dsp);
            }
            Ok(Err(Failure::Throttled(_))) => state.readers_wake.notify_one(),
            // Invalid, unavailable or timed out. Last good points age out independently.
            _ => (),
        }
    }
}

/// A complete replacement for the small position layer allows skipped revisions.
/// Only a changed roster sends the other driver fields again.
pub(crate) async fn updates(
    state: &Arc<State>,
    member: Context,
    access: Dsp,
    after: String,
) -> Result<LiveUpdates> {
    let mut listener = state.topics.subscribe(FLEET, &member.dsp.id);
    let _slot = state.topics.wait_slot()?;
    let mut wait = state.wait(Duration::from_secs(35));
    loop {
        let (who, server) = (member.clone(), state.clone());
        let demand = (!wait.over()).then_some(access);
        let (fleet, next) = state
            .read(move |db| {
                let member = access.revalidate(db, &who)?;
                routes(db, &server, &member, demand)
            })
            .await?;
        let cursor = fleet.cursor.clone();
        if cursor != after || wait.over() {
            let same = cursor
                .split_once(':')
                .zip(after.split_once(':'))
                .is_some_and(|(a, b)| a.0 == b.0);
            if !same {
                return Ok(LiveUpdates {
                    cursor,
                    fleet: Some(fleet),
                    positions: Vec::new(),
                });
            }
            let positions = if cursor == after {
                Vec::new()
            } else {
                fleet
                    .drivers
                    .into_iter()
                    .map(|d| LivePosition {
                        id: d.id,
                        position: d.position,
                        position_at: d.position_at,
                    })
                    .collect()
            };
            return Ok(LiveUpdates {
                cursor,
                fleet: None,
                positions,
            });
        }
        let wake = async {
            if let Some(due) = next {
                tokio::select! {
                    result = listener.changed() => result,
                    _ = tokio::time::sleep_until(due) => Ok(()),
                }
            } else {
                listener.changed().await
            }
        };
        if let Some(Err(_)) = wait.on(wake).await {
            return Err(unavailable());
        }
    }
}

#[cfg(test)]
#[path = "../../tests/backend/gps.rs"]
mod tests;
