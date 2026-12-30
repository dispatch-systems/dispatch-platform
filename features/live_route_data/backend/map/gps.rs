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
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::Duration,
};
use tokio::time::{Instant, timeout};

pub(crate) const FLEET: Topic = Topic("live_route_data");
const INTERVAL: Duration = Duration::from_secs(30);
const LIFETIME_MS: i64 = 300_000;
const SKEW_MS: i64 = 10_000;

pub(super) fn recent(at: i64, now: i64) -> bool {
    at <= now + SKEW_MS && at > now - LIFETIME_MS
}

#[derive(Clone)]
struct Sample {
    point: LivePoint,
    at: i64,
    reported: bool,
}

#[derive(Clone, Copy)]
struct Observation {
    key: u64,
    first: i64,
}

#[derive(Default)]
pub(super) struct Positions {
    last: Option<Instant>,
    revision: u64,
    // Itinerary IDs never leave the current assignment. No trail is retained.
    samples: HashMap<String, Sample>,
    // A timed fix moves here when it stops being live. At most one point per
    // assignment across both maps. Never schedule another expiry for this map.
    last_known: HashMap<String, Sample>,
    // At most one fingerprint per list, even after a fallback expires.
    untimed: HashMap<String, [Option<Observation>; 2]>,
}

impl Positions {
    fn inherit(&mut self, old: &Self, id: &str) {
        if let Some(seen) = old.untimed.get(id) {
            self.untimed.insert(id.to_owned(), *seen);
        }
        if let Some(sample) = old.samples.get(id) {
            self.samples.insert(id.to_owned(), sample.clone());
        } else if let Some(sample) = old.last_known.get(id) {
            self.last_known.insert(id.to_owned(), sample.clone());
        }
    }

    fn apply_lists(&mut self, fixes: Vec<shape::ListFixes>, received: i64, now: i64) {
        // GPS fixes were already checked for clock skew at receipt. Their timestamps
        // can be newer than these lists if committing the poll took time.
        self.expire(now);
        for shape::ListFixes { id, candidates } in fixes {
            let previous = self.untimed.get(&id).copied().unwrap_or_default();
            for (index, candidate) in candidates.into_iter().enumerate() {
                let Some((point, reported)) = candidate else {
                    continue;
                };
                // Age both candidates from first sight, including one hidden by a
                // better fix. Receipt time is never presented as GPS time.
                let at = reported.unwrap_or_else(|| {
                    let mut hasher = DefaultHasher::new();
                    (point.latitude.to_bits(), point.longitude.to_bits()).hash(&mut hasher);
                    let key = hasher.finish();
                    let first = previous
                        .iter()
                        .flatten()
                        .find(|seen| seen.key == key)
                        .map_or(received, |seen| seen.first);
                    self.untimed.entry(id.clone()).or_default()[index] =
                        Some(Observation { key, first });
                    first
                });
                let reported = reported.is_some();
                // An untimed list fallback cannot supersede a confirmed position.
                if self
                    .last_known
                    .get(&id)
                    .is_some_and(|old| !reported || old.at >= at)
                {
                    continue;
                }
                if now.saturating_sub(at) < LIFETIME_MS
                    && self
                        .samples
                        .get(&id)
                        .is_none_or(|old| (reported, at) > (old.reported, old.at))
                {
                    self.last_known.remove(&id);
                    self.samples.insert(
                        id.clone(),
                        Sample {
                            point,
                            at,
                            reported,
                        },
                    );
                }
            }
        }
    }

    fn expire(&mut self, now: i64) {
        let count = self.samples.len();
        self.samples.retain(|id, sample| {
            if now.saturating_sub(sample.at) < LIFETIME_MS {
                return true;
            }
            if sample.reported {
                self.last_known.insert(id.clone(), sample.clone());
            }
            false
        });
        if self.samples.len() != count {
            self.revision += 1;
        }
    }

    fn merge<'a>(
        &mut self,
        scope: &cortex::discovery::Scope,
        drivers: impl IntoIterator<Item = &'a shape::Driver>,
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
                || !recent(at, now)
                || self.last_known.get(driver.id()).is_some_and(|p| p.at >= at)
                || self
                    .samples
                    .get(driver.id())
                    .is_some_and(|p| p.reported && p.at >= at)
            {
                continue;
            }
            let geo = &row["geocode"];
            if let (Some(lat), Some(lon)) = (geo["latitude"].as_f64(), geo["longitude"].as_f64())
                && (lat != 0.0 || lon != 0.0)
                && let Some(point) = LivePoint::at(lat, lon)
            {
                self.last_known.remove(driver.id());
                self.samples.insert(
                    driver.id().to_owned(),
                    Sample {
                        point,
                        at,
                        reported: true,
                    },
                );
                changed = true;
            }
        }
        if changed {
            self.revision += 1;
        }
        changed
    }
}

// During a rescue the rest of the fleet can still use the reply. The assignment
// time also rules out switching away and back before the response arrived.
fn continuous<'a>(
    sent: &'a [shape::Driver],
    active: &'a [shape::Driver],
) -> impl Iterator<Item = &'a shape::Driver> {
    let sent: HashMap<_, _> = sent
        .iter()
        .map(|d| (d.id(), (d.transporter.as_str(), d.shown.assignment_at)))
        .collect();
    active
        .iter()
        .filter(move |d| sent.get(d.id()) == Some(&(d.transporter.as_str(), d.shown.assignment_at)))
}

impl Roster {
    // At publication the roster is still private. These are distinct from request
    // counts: a successful HTTP reply need not contain a usable position.
    pub(super) fn publish_positions(
        &mut self,
        fixes: Vec<shape::ListFixes>,
    ) -> dispatch_core::manifest::Counts {
        let now = db::now();
        let gps = self.gps.get_mut().expect("live GPS");
        gps.apply_lists(fixes, self.updated, now);
        let mut counts = self.shift.health();
        counts.extend(self.shift.protection.tasks.counts());
        let mut fixes = 0;
        let mut oldest = 0;
        let mut age = 0;
        for sample in gps.samples.values().filter(|s| s.reported) {
            let ms = now.saturating_sub(sample.at).max(0) as u64;
            fixes += 1;
            oldest = oldest.max(ms);
            age += ms;
        }
        counts.extend([
            ("gps_drivers", self.drivers.len() as u64),
            ("gps_located", fixes),
            ("gps_missing", self.drivers.len() as u64 - fixes),
            ("gps_oldest_ms", oldest),
            ("gps_mean_ms", age / fixes.max(1)),
        ]);
        counts
    }

    // List polls never keep positions from another station, connection or assignment.
    pub(super) fn carry_shift(&mut self, previous: &Roster) {
        if self.scope != previous.scope
            || self.request != previous.request
            || self.revision != previous.revision
        {
            return;
        }
        // Give a different connection or station its own cache. Late responses
        // from the old scope then have nowhere to write into the new one.
        self.shift = previous.shift.clone();
        let assignments: HashMap<_, _> = previous.drivers.iter().map(|d| (d.id(), d)).collect();
        let old = previous.gps.lock().expect("previous GPS");
        let gps = self.gps.get_mut().expect("live GPS");
        gps.last = old.last;
        for driver in &mut self.drivers {
            if let Some(before) = assignments.get(driver.id())
                && before.transporter == driver.transporter
            {
                driver.shown.assignment_at = before.shown.assignment_at;
                driver.inherit_enrichment(before);
                gps.inherit(&old, driver.id());
            }
        }
        drop(old);
        self.overview.get_mut().expect("stop overview").inherit(
            &mut previous.overview.lock().expect("previous overview"),
            &self.drivers,
            &assignments,
        );
        self.keep_baselines(previous);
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
                driver.position_at = sample.reported.then_some(sample.at);
            } else if let Some(sample) = gps.last_known.get(&driver.id) {
                driver.last_known = Some(sample.point.clone());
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
    ) -> Result<Arc<Roster>> {
        let member = access.revalidate(db, member)?;
        let dsp = &member.dsp.id;
        let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
        let active = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
        if !member.has(super::SWITCH) {
            return Err(missing());
        }
        // A connection, day or station change invalidates the entire request.
        if !Arc::ptr_eq(&active.shift, &self.shift) {
            return Err(missing());
        }
        Ok(active)
    }

    fn admit(
        self: &Arc<Self>,
        db: &Store,
        state: &State,
        access: Dsp,
        member: &Context,
    ) -> Result<()> {
        let active = self.authorized(db, state, access, member)?;
        // Never send an outdated list of transporter IDs after waiting for admission.
        if !Arc::ptr_eq(self, &active)
            && (active.drivers.len() != self.drivers.len()
                || continuous(&self.drivers, &active.drivers).count() != self.drivers.len())
        {
            return Err(missing());
        }
        Ok(())
    }

    fn receive(&self, dsp: &str, body: &Value) -> bool {
        // A poll can publish after revalidation. Take the same locks in the same
        // order as publish so the next roster either inherits or receives this reply.
        let Some(day) = super::active_day(dsp) else {
            return false;
        };
        let latest = day.latest.lock().expect("live roster");
        let Some(active) = latest.as_ref() else {
            return false;
        };
        if !Arc::ptr_eq(&active.shift, &self.shift) {
            return false;
        }
        active.gps.lock().expect("live GPS").merge(
            &active.scope,
            continuous(&self.drivers, &active.drivers),
            body,
            db::now(),
        )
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
                        .read(move |db| roster.admit(db, &server, access, &member))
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
                        Ok(self.receive(&member.dsp.id, &body))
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
                        last_known: d.last_known,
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
