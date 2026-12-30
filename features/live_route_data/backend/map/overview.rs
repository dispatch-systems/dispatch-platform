//! Share a compact map across viewers of a continuous assignment. This index
//! never authorizes a route detail or a parcel lookup.
use super::{READER, SWITCH, ShiftCache, current, missing, shape::Driver};
use crate::api::rows::{Edits, MapRow};
use crate::api::types::{
    LiveMapRoute, LiveMapStop, LiveOverview, LivePackageIssue, LiveRouteDetail, LiveStop,
    LiveStopPopup, LiveStopSummary,
};
use dispatch_core::{Result, State, accounts::Context, db::Store, manifest::LiveReader};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::Duration,
};
use tokio::time::Instant;

const MAX_STOPS: usize = 65_536;
// The client renews every four seconds while filling. Give an admitted
// request its own deadline so a heartbeat never invalidates it mid-flight.
const VIEW_LIFETIME: Duration = Duration::from_secs(6);
pub(super) const SPACING: Duration = Duration::from_millis(500);
const RETRY: Duration = Duration::from_secs(20);
const CHANGED: Duration = Duration::from_secs(30);
const IDLE_PROGRESS: Duration = Duration::from_secs(180);
const RECHECK: Duration = Duration::from_secs(300);
const EXPIRE: Duration = Duration::from_secs(600);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Change {
    Quiet,
    Progress,
    Issues,
}

#[derive(Clone)]
struct Projection {
    route: Arc<MapRow>,
    revision: u64,
    // At most one preceding version per row. Slower viewers get the current row.
    patch: Option<(u64, Arc<Edits>)>,
}

impl Projection {
    fn updated(old: Option<&Self>, route: LiveMapRoute, revision: u64) -> Self {
        if let Some(old) = old
            && **old.route == route
        {
            return old.clone();
        }
        let patch = old.and_then(|old| {
            old.route
                .edits(&route)
                .map(|edits| (old.revision, Arc::new(edits)))
        });
        Self {
            route: Arc::new(MapRow::new(route)),
            revision,
            patch,
        }
    }
}

#[derive(Clone)]
struct Entry {
    all: Projection,
    facts: Arc<[LiveStopSummary]>,
    issues: Projection,
    counts: [usize; 3],
    packages: usize,
    read: Instant,
    change: Change,
    inherited: bool,
}

pub(super) struct Viewer {
    member: Context,
    until: Instant,
}

impl Viewer {
    pub(super) fn check(&self, db: &Store, dsp: &str) -> Result<()> {
        if self.until + super::BG_STEP_DEADLINE <= Instant::now() || self.member.dsp.id != dsp {
            return Err(missing());
        }
        let member = crate::api::routes::VIEW.revalidate(db, &self.member)?;
        if !member.has(SWITCH) || member.dsp.id != dsp {
            return Err(missing());
        }
        Ok(())
    }
}

pub(super) enum Demand {
    Scheduled,
    Viewed(Arc<Viewer>),
}

pub(super) enum Work<'a> {
    Wait(Instant),
    Read(&'a Driver, Demand),
    Totes(&'a Driver),
}

struct Retry {
    until: Instant,
    this_poll: bool,
}

impl Retry {
    fn after(delay: Duration) -> Self {
        Self {
            until: Instant::now() + delay,
            this_poll: true,
        }
    }
}

// Once every new load has had a turn, rotate through available work. Keep
// the turn across list polls, which can arrive faster than a full sweep.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Turn {
    #[default]
    Refresh,
    Totes,
    Retry,
}

#[derive(Default)]
pub(super) struct Index {
    routes: BTreeMap<String, Entry>,
    revision: u64,
    scope: Option<String>,
    counts: [usize; 3],
    packages: usize,
    viewer: Option<Arc<Viewer>>,
    retry: HashMap<String, Retry>,
    turn: Turn,
}

fn point(stop: &LiveStop) -> LiveMapStop {
    let issues: Vec<_> = stop
        .packages
        .iter()
        .filter_map(|p| {
            Some(LivePackageIssue {
                kind: p.exception?,
                tracking: p.tracking.clone(),
                reason: p.reason.clone(),
            })
        })
        .collect();
    let state = if !issues.is_empty() {
        "issue"
    } else if !stop.packages.is_empty()
        && stop.packages.iter().all(|p| {
            p.status == "delivered"
                || (p.task.as_deref() == Some("PICK_UP") && p.status == "picked_up")
        })
    {
        "completed"
    } else {
        "left"
    };
    LiveMapStop {
        pickup: (!stop.packages.is_empty()
            && stop
                .packages
                .iter()
                .all(|p| p.task.as_deref() == Some("PICK_UP")))
        .then_some(true),
        id: stop.id.clone(),
        number: stop.number,
        address: stop.address.clone(),
        position: stop.position.clone(),
        state,
        reason: issues.first().and_then(|p| p.reason.clone()),
        exceptions: (!issues.is_empty()).then_some(issues),
    }
}

fn bucket(stop: &LiveMapStop) -> usize {
    match stop.state {
        "issue" => 2,
        "completed" => 1,
        _ => 0,
    }
}

fn change(before: &Driver, current: &Driver) -> Change {
    let (a, b) = (&before.shown, &current.shown);
    if a.issues != b.issues {
        Change::Issues
    } else if a.completed != b.completed
        || a.total != b.total
        || a.delivered != b.delivered
        || a.remaining != b.remaining
        || before.package_summary != current.package_summary
    {
        Change::Progress
    } else {
        Change::Quiet
    }
}

impl Index {
    pub(super) fn scope(&mut self) -> Result<String> {
        if let Some(scope) = &self.scope {
            return Ok(scope.clone());
        }
        let scope = dispatch_core::foundation::crypto::id("map")?;
        self.scope = Some(scope.clone());
        Ok(scope)
    }

    fn insert(&mut self, id: String, entry: Entry) {
        for (total, n) in self.counts.iter_mut().zip(entry.counts) {
            *total += n;
        }
        self.packages += entry.packages;
        self.routes.insert(id, entry);
    }

    // carry_shift has already matched the session, station, driver and load.
    // Only the projection survives. Never copy task access or a viewer's grant.
    pub(super) fn inherit(
        &mut self,
        previous: &mut Self,
        drivers: &[Driver],
        old: &HashMap<&str, &Driver>,
    ) {
        let now = Instant::now();
        self.turn = previous.turn;
        self.revision = previous.revision;
        let mut continuous = old.len() == drivers.len();
        for driver in drivers {
            let id = driver.id();
            let Some(before) = old.get(id) else {
                continuous = false;
                continue;
            };
            if !Arc::ptr_eq(&driver.enrichment, &before.enrichment) {
                continuous = false;
                continue;
            }
            // Keep the attempt order even after cooldown. Otherwise the same
            // few bad itineraries can lead every new poll.
            if let Some(retry) = previous.retry.get(id) {
                self.retry.insert(
                    id.to_owned(),
                    Retry {
                        until: retry.until,
                        this_poll: false,
                    },
                );
            }
            let Some(row) = previous.routes.get(id) else {
                continue;
            };
            if now.duration_since(row.read) >= EXPIRE {
                // Drop the stops, but keep this load in the queue by expiry
                // time. A long sweep must reach untouched loads first. Keep
                // any cooldown from a more recent failed refresh.
                self.retry.entry(id.to_owned()).or_insert(Retry {
                    until: row.read + EXPIRE,
                    this_poll: false,
                });
                continue;
            }
            let mut entry = row.clone();
            entry.change = entry.change.max(change(before, driver));
            entry.inherited = true;
            self.insert(id.to_owned(), entry);
        }
        // Transfer, never copy, the cursor namespace. A late write to the retired
        // roster cannot give two different payloads the same cursor.
        if continuous && self.routes.len() == previous.routes.len() {
            self.scope = previous.scope.take();
        }
    }

    fn candidate<'a>(
        &self,
        drivers: &'a [Driver],
        now: Instant,
        viewed: bool,
    ) -> Option<&'a Driver> {
        drivers
            .iter()
            .filter_map(|d| {
                let retry = self.retry.get(d.id());
                if retry.is_some_and(|r| now < r.until || (!viewed && r.this_poll)) {
                    return None;
                }
                let (read, changed_issues) = match self.routes.get(d.id()) {
                    None => (None, false),
                    Some(row) => {
                        // Scheduled work only refreshes projections inherited from an
                        // earlier roster. A long pass cannot start rereading itself.
                        if !viewed && !row.inherited {
                            return None;
                        }
                        let delay = match row.change {
                            Change::Quiet => RECHECK,
                            Change::Progress if !viewed => IDLE_PROGRESS,
                            Change::Progress | Change::Issues => CHANGED,
                        };
                        if now.duration_since(row.read) < delay {
                            return None;
                        }
                        (Some(row.read), row.change == Change::Issues)
                    }
                };
                // New loads always go first. Among the rest, alternate
                // refreshes (issues first) with retries (oldest due first).
                let first_attempt = read.is_none() && retry.is_none();
                let prefer_retry = self.turn != Turn::Refresh;
                let rank = (
                    !first_attempt,
                    retry.is_some() != prefer_retry,
                    retry.map(|r| r.until),
                    !changed_issues,
                    d.shown.issues == 0,
                    read,
                );
                Some((rank, d))
            })
            .min_by_key(|(rank, _)| *rank)
            .map(|(_, d)| d)
    }

    pub(super) fn work<'a>(
        &mut self,
        drivers: &'a [Driver],
        next: Option<Instant>,
        scheduled: Option<&ShiftCache>,
    ) -> Option<Work<'a>> {
        let now = Instant::now();
        let viewer = self.viewer.as_ref().filter(|v| now < v.until);
        if viewer.is_none() && scheduled.is_none() {
            return None;
        }
        let candidate = self.candidate(drivers, now, viewer.is_some());
        // A new load always goes first. Skip empty turns, so a backlog of
        // refreshes alone can't block tote capture, or vice versa.
        let batch_turn = match candidate {
            None => true,
            Some(_) if self.turn == Turn::Retry => false,
            Some(d) => {
                self.retry.contains_key(d.id())
                    || (self.turn == Turn::Totes && self.routes.contains_key(d.id()))
            }
        };
        if batch_turn
            && let Some(shift) = scheduled.filter(|s| s.has_room())
            && let Some(driver) = shift
                .protection
                .tasks
                .next_batch(drivers.iter().filter(|d| {
                    // A saved batch needs no new itinerary. Its last delivery
                    // may have finished while the task service was unavailable.
                    d.enrichment.due(d.readiness)
                        && (d.enrichment.has_batch()
                            || (d.shown.total > d.shown.completed
                                && !self.retry.contains_key(d.id())))
                }))
        {
            self.turn = Turn::Retry;
            return Some(Work::Totes(driver));
        }
        let driver = candidate?;
        if let Some(at) = next.filter(|&at| at > now) {
            return Some(Work::Wait(at));
        }
        self.turn = if self.retry.contains_key(driver.id()) {
            Turn::Refresh
        } else {
            Turn::Totes
        };
        self.retry
            .insert(driver.id().to_owned(), Retry::after(RETRY));
        Some(Work::Read(
            driver,
            viewer.cloned().map_or(Demand::Scheduled, Demand::Viewed),
        ))
    }

    pub(super) fn forward(&mut self, detail: &LiveRouteDetail, source: &Driver, current: &Driver) {
        if Arc::ptr_eq(&source.enrichment, &current.enrichment) {
            // The itinerary may predate an exception in the newer summary.
            self.store(detail, current.shown.assignment_at, change(source, current));
        }
    }

    pub(super) fn remember(
        &mut self,
        detail: &LiveRouteDetail,
        assignment_at: i64,
    ) -> Option<Arc<[LiveStopSummary]>> {
        self.store(detail, assignment_at, Change::Quiet)
    }

    fn store(
        &mut self,
        detail: &LiveRouteDetail,
        assignment_at: i64,
        change: Change,
    ) -> Option<Arc<[LiveStopSummary]>> {
        let old = self.routes.remove(&detail.id);
        if let Some(entry) = &old {
            for (total, n) in self.counts.iter_mut().zip(entry.counts) {
                *total -= n;
            }
            self.packages -= entry.packages;
        }
        // A removed row cannot be represented by a changed-route response.
        if self.counts.iter().sum::<usize>() + detail.stops.len() > MAX_STOPS {
            if old.is_some() {
                self.scope = None;
            }
            self.retry.insert(detail.id.clone(), Retry::after(RECHECK));
            return None;
        }
        self.retry.remove(&detail.id);
        let mut counts = [0; 3];
        let mut packages = 0;
        let mut issues = Vec::new();
        let mut stops = Vec::with_capacity(detail.stops.len());
        for mut stop in detail.stops.iter().map(point) {
            counts[bucket(&stop)] += 1;
            if let Some(exceptions) = stop.exceptions.take() {
                packages += exceptions.len();
                issues.push(LiveMapStop {
                    exceptions: Some(exceptions),
                    ..stop.clone()
                });
            }
            stops.push(stop);
        }
        // Only Issues owns parcel details. Build each view once for all viewers,
        // and advance its row revision only for a visible change.
        let next = self.revision + 1;
        let route = |stops| LiveMapRoute {
            id: detail.id.clone(),
            assignment_at,
            stops,
        };
        let all = Projection::updated(old.as_ref().map(|e| &e.all), route(stops), next);
        let issues = Projection::updated(old.as_ref().map(|e| &e.issues), route(issues), next);
        if all.revision == next || issues.revision == next {
            self.revision = next;
        }
        let facts: Arc<[_]> = detail
            .stops
            .iter()
            .zip(&all.route.stops)
            .map(|(stop, marker)| super::popup::summary(stop, marker))
            .collect();
        self.insert(
            detail.id.clone(),
            Entry {
                all,
                facts: facts.clone(),
                issues,
                counts,
                packages,
                read: Instant::now(),
                change,
                inherited: false,
            },
        );
        Some(facts)
    }

    fn snapshot(
        &mut self,
        updated_at: i64,
        view: &str,
        after: Option<&str>,
        delta: bool,
        fill: bool,
    ) -> Result<LiveOverview> {
        // An older server treats the opt-in prefix as a new cursor and sends a full map.
        let points = after
            .and_then(|s| s.strip_prefix("points:"))
            .filter(|_| delta && view == "all");
        let after = points.or(after);
        let mut edits = Vec::new();
        let prefix = format!("{}:{}:", self.scope()?, view);
        let cursor = format!("{prefix}{}", self.revision);
        let [left, completed, issues] = self.counts;
        let package_issues = self.packages;
        let loaded = self.routes.len();
        let since = after
            .filter(|_| delta && view != "drivers")
            .and_then(|s| s.strip_prefix(&prefix)?.parse::<u64>().ok())
            .filter(|n| *n < self.revision);
        let routes = (view != "drivers" && after != Some(&cursor)).then(|| {
            self.routes
                .values()
                .map(|entry| {
                    if view == "issues" {
                        &entry.issues
                    } else {
                        &entry.all
                    }
                })
                .filter(|row| since.is_none_or(|n| row.revision > n))
                .filter_map(|row| {
                    if points.is_some()
                        && let Some((from, changes)) = &row.patch
                        && since.is_some_and(|n| n >= *from)
                    {
                        edits.push(changes.clone());
                        return None;
                    }
                    Some(row.route.clone())
                })
                .collect::<Vec<_>>()
        });
        Ok(LiveOverview {
            updated_at,
            cursor,
            base: since.and(after).map(str::to_owned),
            edits: (!edits.is_empty()).then_some(edits),
            refreshing: fill,
            package_issues,
            loaded,
            left,
            completed,
            issues,
            routes,
        })
    }
}

impl Index {
    fn visible(&self, id: &str, assignment: i64, scope: &str) -> Option<&Entry> {
        self.routes.get(id).filter(|row| {
            self.scope.as_deref() == Some(scope)
                && row.all.route.assignment_at == assignment
                && row.read.elapsed() < EXPIRE
        })
    }
}

/// Read only what the map has already collected. Current task membership
/// comes from the selected roster, never from a carried marker.
pub(crate) fn popup(
    db: &Store,
    state: &State,
    member: &Context,
    id: &str,
    assignment: i64,
    scope: &str,
    stop: &str,
) -> Result<Option<LiveStopPopup>> {
    let roster = super::selected(
        db,
        state,
        crate::api::routes::VIEW,
        member,
        id,
        Some(assignment),
    )?;
    let (route, facts) = {
        let index = roster.overview.lock().expect("stop overview");
        let Some(row) = index.visible(id, assignment, scope) else {
            return Ok(None);
        };
        (row.all.route.clone(), row.facts.clone())
    };
    let mut matches = route.stops.iter().enumerate().filter(|(_, s)| s.id == stop);
    let Some((index, point)) = matches.next() else {
        return Ok(None);
    };
    if matches.next().is_some() {
        return Ok(None);
    }
    let current = roster
        .route_tasks
        .lock()
        .expect("live route tasks")
        .get(id)
        .cloned();
    let packages = current
        .and_then(|r| r.packages(&facts, index, stop, &roster.shift))
        .unwrap_or_default();
    Ok(Some(LiveStopPopup {
        id: point.id.clone(),
        number: point.number,
        state: point.state,
        updated_at: roster.updated,
        summary: facts[index].clone(),
        packages,
    }))
}

/// An early map for a slow opening. Never request work, extend a viewer lease,
/// or authorize parcel details from this projection.
pub(crate) fn opening(
    db: &Store,
    state: &State,
    member: &Context,
    id: &str,
    assignment: i64,
    scope: &str,
) -> Result<Option<Arc<MapRow>>> {
    let roster = super::selected(
        db,
        state,
        crate::api::routes::VIEW,
        member,
        id,
        Some(assignment),
    )?;
    let index = roster.overview.lock().expect("stop overview");
    Ok(index
        .visible(id, assignment, scope)
        .map(|row| row.all.route.clone()))
}

pub(crate) fn read(
    db: &Store,
    state: &State,
    member: &Context,
    view: &str,
    after: Option<&str>,
    delta: bool,
) -> Result<LiveOverview> {
    if !member.has(SWITCH) {
        return Err(missing());
    }
    let dsp = &member.dsp.id;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(missing)?;
    let roster = current(db, state, dsp, schedule)?.ok_or_else(missing)?;
    let mut index = roster.overview.lock().expect("stop overview");
    let now = Instant::now();
    let fill = view != "drivers"
        && !super::demo(&db.config)
        && index.candidate(&roster.drivers, now, true).is_some();
    if fill {
        index.viewer = Some(Arc::new(Viewer {
            member: member.clone(),
            until: now + VIEW_LIFETIME,
        }));
    }
    let answer = index.snapshot(roster.updated, view, after, delta, fill)?;
    drop(index);
    if fill && let (Some(day), Some(server)) = (roster.day.upgrade(), roster.server.upgrade()) {
        super::start_scan(server, dsp.clone(), day);
    }
    Ok(answer)
}

#[cfg(test)]
#[path = "../../tests/backend/overview.rs"]
mod tests;
