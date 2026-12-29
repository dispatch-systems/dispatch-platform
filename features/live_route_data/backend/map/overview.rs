//! Share a compact map across viewers of a continuous assignment. This index
//! never authorizes a route detail or a parcel lookup.
use super::{READER, SWITCH, ShiftCache, current, missing, shape::Driver};
use crate::api::types::{
    LiveMapRoute, LiveMapStop, LiveOverview, LivePackageIssue, LiveRouteDetail, LiveStop,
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
struct Entry {
    route: Arc<LiveMapRoute>,
    read: Instant,
    change: Change,
    revision: u64,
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
    reset: u64,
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
    // carry_shift has already matched the session, station, driver and load.
    // Only the projection survives. Never copy task access or a viewer's grant.
    pub(super) fn inherit(
        &mut self,
        previous: &Self,
        drivers: &[Driver],
        old: &HashMap<&str, &Driver>,
    ) {
        let now = Instant::now();
        self.turn = previous.turn;
        for driver in drivers {
            let id = driver.id();
            let Some(before) = old.get(id) else { continue };
            if !Arc::ptr_eq(&driver.enrichment, &before.enrichment) {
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
            entry.revision = 0;
            for stop in &entry.route.stops {
                self.counts[bucket(stop)] += 1;
                self.packages += stop.exceptions.as_ref().map_or(0, Vec::len);
            }
            self.routes.insert(id.to_owned(), entry);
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
                        if !viewed && row.revision != 0 {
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
            && scheduled.is_some_and(ShiftCache::has_room)
            && let Some(driver) = drivers.iter().find(|d| {
                d.shown.total > d.shown.completed
                    && d.enrichment.due(d.readiness)
                    // A saved batch needs no new itinerary, even at map capacity.
                    && (!self.retry.contains_key(d.id()) || d.enrichment.has_batch())
            })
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

    pub(super) fn remember(&mut self, detail: &LiveRouteDetail, assignment_at: i64) {
        self.store(detail, assignment_at, Change::Quiet);
    }

    fn store(&mut self, detail: &LiveRouteDetail, assignment_at: i64, change: Change) {
        self.revision += 1;
        if let Some(old) = self.routes.remove(&detail.id) {
            for stop in &old.route.stops {
                self.counts[bucket(stop)] -= 1;
                self.packages -= stop.exceptions.as_ref().map_or(0, Vec::len);
            }
        }
        // Keep coverage honest under pressure. Never publish part of a route.
        if self.counts.iter().sum::<usize>() + detail.stops.len() > MAX_STOPS {
            self.reset = self.revision;
            self.retry.insert(detail.id.clone(), Retry::after(RECHECK));
            return;
        }
        self.retry.remove(&detail.id);
        let stops: Vec<_> = detail.stops.iter().map(point).collect();
        for stop in &stops {
            self.counts[bucket(stop)] += 1;
            self.packages += stop.exceptions.as_ref().map_or(0, Vec::len);
        }
        self.routes.insert(
            detail.id.clone(),
            Entry {
                route: Arc::new(LiveMapRoute {
                    id: detail.id.clone(),
                    assignment_at,
                    stops,
                }),
                read: Instant::now(),
                revision: self.revision,
                change,
            },
        );
    }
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
    let prefix = format!("{}:{}:", roster.updated, view);
    let cursor = format!("{prefix}{}", index.revision);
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
    let [left, completed, issues] = index.counts;
    let package_issues = index.packages;
    let loaded = index.routes.len();
    let since = after
        .filter(|_| delta && view != "drivers")
        .and_then(|s| s.strip_prefix(&prefix)?.parse::<u64>().ok())
        .filter(|n| (index.reset..index.revision).contains(n));
    let routes = (view != "drivers" && after != Some(&cursor)).then(|| {
        index
            .routes
            .values()
            .filter(|row| since.is_none_or(|n| row.revision > n))
            .map(|row| row.route.clone())
            .collect::<Vec<_>>()
    });
    drop(index);
    if fill && let (Some(day), Some(server)) = (roster.day.upgrade(), roster.server.upgrade()) {
        super::start_scan(server, dsp.clone(), day);
    }
    Ok(LiveOverview {
        updated_at: roster.updated,
        cursor,
        base: since.and(after).map(str::to_owned),
        refreshing: fill,
        package_issues,
        loaded,
        left,
        completed,
        issues,
        routes: routes.map(|rows| {
            rows.into_iter()
                .map(|r| LiveMapRoute {
                    id: r.id.clone(),
                    assignment_at: r.assignment_at,
                    stops: r
                        .stops
                        .iter()
                        .filter(|p| view == "all" || p.state == "issue")
                        .map(|p| LiveMapStop {
                            id: p.id.clone(),
                            number: p.number,
                            address: p.address.clone(),
                            position: p.position.clone(),
                            state: p.state,
                            reason: p.reason.clone(),
                            exceptions: if view == "issues" {
                                p.exceptions.clone()
                            } else {
                                None
                            },
                        })
                        .collect(),
                })
                .collect()
        }),
    })
}

#[cfg(test)]
#[path = "../../tests/backend/overview.rs"]
mod tests;
