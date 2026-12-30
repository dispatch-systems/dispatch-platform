//! Compact shift-scoped in-memory cache for tote labels, customer notes, and access codes.
//!
//! Amazon Cortex clears `bagName` once a driver delivers a package. Capturing totes before
//! delivery and keeping them sticky here preserves tote history for the whole shift with
//! minimal RAM (interned `Arc<str>` tote labels, empty-zero `Option<Arc<[String]>>` notes,
//! bounded entry count) and zero disk growth. Multiple dashboard viewers read concurrently
//! through an `RwLock` without blocking behind Cortex fetches.
use super::{
    shape::{Driver, Readiness, StopTaskRef},
    updates::Comparison,
};
use crate::api::types::{LiveParcelDetails, LiveStop, LiveStopDetails};
use dispatch_cortex::routes::{TaskDetail, TaskDetailQuery};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::time::Instant;

/// Upper bound on cached parcels per DSP shift (~120 routes × 250 pkgs).
const MAX_PARCELS: usize = 32_768;

#[derive(Clone, Default)]
struct Entry {
    tote: Option<Arc<str>>,
    notes: Option<Arc<[String]>>,
    access_codes: Option<Arc<[String]>>,
    fetched: bool,
    retry_at: Option<tokio::time::Instant>,
}

#[derive(Clone, Default)]
pub(super) struct ParcelSnapshot {
    pub tote: Option<String>,
    pub notes: Vec<String>,
    pub access_codes: Vec<String>,
    pub fetched: bool,
}

pub(super) struct RouteTaskIndex {
    pub rms_route_id: Option<String>,
    pub stops: HashMap<String, Vec<StopTaskRef>>,
}

impl RouteTaskIndex {
    pub(super) fn same_membership(&self, next: &Self) -> bool {
        self.rms_route_id == next.rms_route_id
            && self.stops.len() == next.stops.len()
            && self.stops.iter().all(|(id, tasks)| {
                next.stops.get(id).is_some_and(|other| {
                    tasks.len() == other.len()
                        && tasks.iter().zip(other).all(|(a, b)| {
                            a.parcel_id == b.parcel_id
                                && a.query == b.query
                                && a.tracking == b.tracking
                        })
                })
            })
    }
}

#[derive(Default)]
struct Replies {
    comparisons: u64,
    candidates: u64,
    missed: u64,
    identical: u64,
    expanded: u64,
    refreshes: u64,
    skips: u64,
    skip_misses: u64,
    routing: u64,
    deliveries: u64,
    issues: u64,
    estimates: u64,
    totes: u64,
    requested: u64,
    omitted: u64,
    recovered: u64,
    without_tote: u64,
    missing_id: u64,
    missing_tracking: u64,
}

#[derive(Default)]
struct State {
    replies: Replies,
    totes: HashSet<Arc<str>>,
    parcels: HashMap<TaskDetailQuery, Entry>,
    by_tracking: HashMap<String, Arc<str>>,
}

impl State {
    fn intern_tote(&mut self, raw: &str) -> Option<Arc<str>> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 64 {
            return None;
        }
        if let Some(existing) = self.totes.get(trimmed) {
            return Some(existing.clone());
        }
        let arc: Arc<str> = Arc::from(trimmed);
        self.totes.insert(arc.clone());
        Some(arc)
    }

    fn set_tote(&mut self, query: Option<TaskDetailQuery>, tracking: Option<&str>, raw: &str) {
        let Some(tote) = self.intern_tote(raw) else {
            return;
        };
        if let Some(tr) = query
            && (self.parcels.contains_key(&tr) || self.parcels.len() < MAX_PARCELS)
        {
            self.parcels.entry(tr).or_default().tote = Some(tote.clone());
        }
        if let Some(tba) = tracking.filter(|s| !s.is_empty())
            && (self.by_tracking.contains_key(tba) || self.by_tracking.len() < MAX_PARCELS)
        {
            self.by_tracking.insert(tba.to_owned(), tote);
        }
    }
}

#[derive(Default)]
pub(super) struct ShiftCache {
    pub(super) protection: super::retry::Protection,
    state: RwLock<State>,
}

impl ShiftCache {
    pub(super) fn health(&self) -> dispatch_core::manifest::Counts {
        let replies = std::mem::take(&mut self.state.write().expect("shift cache").replies);
        vec![
            ("detail_comparisons", replies.comparisons),
            ("detail_identical", replies.identical),
            ("detail_skip_candidates", replies.candidates),
            ("detail_skip_misses", replies.missed),
            ("detail_expanded_candidates", replies.expanded),
            ("detail_refreshes", replies.refreshes),
            ("detail_would_skip", replies.skips),
            ("detail_would_miss", replies.skip_misses),
            ("detail_changed_routing", replies.routing),
            ("detail_changed_delivery", replies.deliveries),
            ("detail_changed_issue", replies.issues),
            ("detail_changed_eta", replies.estimates),
            ("detail_changed_tote", replies.totes),
            ("tasks_requested", replies.requested),
            ("tasks_omitted", replies.omitted),
            ("tasks_recovered", replies.recovered),
            ("tasks_without_tote", replies.without_tote),
            ("tasks_missing_id", replies.missing_id),
            ("tasks_missing_tracking", replies.missing_tracking),
        ]
    }

    pub(super) fn compared(&self, result: Comparison) {
        let mut state = self.state.write().expect("shift cache");
        let replies = &mut state.replies;
        replies.comparisons += 1;
        replies.identical += u64::from(result.identical);
        replies.candidates += u64::from(result.candidate);
        replies.missed += u64::from(result.candidate && !result.identical);
        replies.expanded += u64::from(result.expanded);
        replies.refreshes += u64::from(result.refresh);
        if result.skip {
            replies.skips += 1;
            replies.skip_misses += u64::from(!result.identical || result.routing);
            replies.routing += u64::from(result.routing);
            replies.deliveries += u64::from(result.delivery);
            replies.issues += u64::from(result.issue);
            replies.estimates += u64::from(result.eta);
            replies.totes += u64::from(result.tote);
        }
    }

    pub(super) fn inspected(&self, route: &RouteTaskIndex) {
        let mut id = 0;
        let mut tracking = 0;
        for task in route.stops.values().flatten() {
            id += u64::from(task.query.is_none());
            tracking += u64::from(task.tracking.is_none());
        }
        let mut state = self.state.write().expect("shift cache");
        state.replies.missing_id += id;
        state.replies.missing_tracking += tracking;
    }

    pub(super) fn clear(&self) {
        let mut guard = self.state.write().expect("shift cache");
        guard.totes.clear();
        guard.parcels.clear();
        guard.by_tracking.clear();
    }

    pub(super) fn record_tote(
        &self,
        query: Option<TaskDetailQuery>,
        tracking: Option<&str>,
        raw: &str,
    ) {
        let mut guard = self.state.write().expect("shift cache");
        guard.set_tote(query, tracking, raw);
    }

    pub(super) fn lookup(
        &self,
        query: Option<&TaskDetailQuery>,
        tracking: Option<&str>,
    ) -> ParcelSnapshot {
        let guard = self.state.read().expect("shift cache");
        let entry = query.and_then(|id| guard.parcels.get(id));
        let tote = entry
            .and_then(|e| e.tote.as_deref())
            .or_else(|| tracking.and_then(|tba| guard.by_tracking.get(tba).map(|s| s.as_ref())))
            .map(str::to_owned);
        ParcelSnapshot {
            tote,
            notes: entry
                .and_then(|e| e.notes.as_ref())
                .map(|n| n.to_vec())
                .unwrap_or_default(),
            access_codes: entry
                .and_then(|e| e.access_codes.as_ref())
                .map(|c| c.to_vec())
                .unwrap_or_default(),
            fetched: entry.is_some_and(|e| e.fetched),
        }
    }

    /// Keep pickup and drop-off notes separate even when the parcel has one trId.
    /// Group requests by type since Cortex can omit taskType from the reply.
    pub(super) fn missing_queries(&self, tasks: &[StopTaskRef]) -> Vec<TaskDetailQuery> {
        let guard = self.state.read().expect("shift cache");
        let now = tokio::time::Instant::now();
        let mut out: Vec<_> = tasks
            .iter()
            .filter_map(|task| task.query.as_ref())
            .filter(|q| {
                !guard
                    .parcels
                    .get(*q)
                    .is_some_and(|e| e.fetched || e.retry_at.is_some_and(|at| at > now))
            })
            .cloned()
            .collect();
        out.sort_unstable_by(|a, b| (&a.task_type, &a.tr_id).cmp(&(&b.task_type, &b.tr_id)));
        out.dedup();
        out
    }

    // Preserve an interactive answer even when the shift has no space for more
    // entries. This second cache belongs only to the open stop and is dropped
    // as soon as the answer has been assembled.
    pub(super) fn record_stop_batch(
        &self,
        requested: &[TaskDetailQuery],
        details: &[TaskDetail],
        tracking: &HashMap<&str, &str>,
        overflow: &mut Option<Self>,
    ) {
        if !self.record_details(requested, details, tracking)
            && self.state.read().expect("shift cache").parcels.len() >= MAX_PARCELS
        {
            overflow
                .get_or_insert_with(Self::default)
                .record_details(requested, details, tracking);
        }
    }

    /// Only cache unambiguous matches. A missing row may be temporary. Cool it down
    /// for one GPS interval so concurrent opens cannot create a retry storm.
    pub(super) fn record_details(
        &self,
        requested: &[TaskDetailQuery],
        details: &[TaskDetail],
        tracking_by_tr: &HashMap<&str, &str>,
    ) -> bool {
        let mut guard = self.state.write().expect("shift cache");
        let mut found = HashMap::new();
        for item in details {
            found
                .entry(item.tr_id.as_str())
                .and_modify(|hit| *hit = None)
                .or_insert(Some(item));
        }
        let mut complete = true;
        for query in requested {
            guard.replies.requested += 1;
            let matched = found
                .get(query.tr_id.as_str())
                .copied()
                .flatten()
                .filter(|item| {
                    item.task_type
                        .as_ref()
                        .is_none_or(|kind| kind == &query.task_type)
                });
            let tracking = tracking_by_tr.get(query.tr_id.as_str()).copied();
            let previous = guard.parcels.get(query);
            let recovered =
                previous.is_some_and(|entry| entry.retry_at.is_some()) && matched.is_some();
            let no_tote = matched.is_some_and(|item| item.bag.is_none())
                && !previous.is_some_and(|entry| entry.tote.is_some())
                && !tracking.is_some_and(|id| guard.by_tracking.contains_key(id));
            guard.replies.without_tote += u64::from(no_tote);
            guard.replies.recovered += u64::from(recovered);
            guard.replies.omitted += u64::from(matched.is_none());
            if !guard.parcels.contains_key(query) && guard.parcels.len() >= MAX_PARCELS {
                complete = false;
                continue;
            }
            let Some(item) = matched else {
                complete = false;
                guard.parcels.entry(query.clone()).or_default().retry_at =
                    Some(tokio::time::Instant::now() + std::time::Duration::from_secs(30));
                continue;
            };
            if let Some(tote) = item.bag.as_deref() {
                guard.set_tote(Some(query.clone()), tracking, tote);
            }
            let entry = guard.parcels.entry(query.clone()).or_default();
            if !item.notes.is_empty() {
                entry.notes = Some(Arc::from(item.notes.as_slice()));
            }
            if !item.access_codes.is_empty() {
                entry.access_codes = Some(Arc::from(item.access_codes.as_slice()));
            }
            entry.fetched = true;
            entry.retry_at = None;
        }
        complete
    }

    pub(super) fn stop_details(&self, stop_id: &str, tasks: &[StopTaskRef]) -> LiveStopDetails {
        self.stop_with_overflow(stop_id, tasks, None)
    }

    pub(super) fn stop_with_overflow(
        &self,
        stop_id: &str,
        tasks: &[StopTaskRef],
        overflow: Option<&Self>,
    ) -> LiveStopDetails {
        let guard = self.state.read().expect("shift cache");
        let extra = overflow.map(|cache| cache.state.read().expect("extra stop details"));
        let mut retry_after_ms = None;
        let parcels = tasks
            .iter()
            .filter_map(|task| {
                let query = task.query.as_ref()?;
                let entry = guard
                    .parcels
                    .get(query)
                    .or_else(|| extra.as_ref()?.parcels.get(query));
                if !entry.is_some_and(|e| e.fetched) {
                    if let Some(at) = entry.and_then(|e| e.retry_at) {
                        let wait = at.saturating_duration_since(Instant::now()).as_millis() as u32;
                        retry_after_ms = Some(wait.max(retry_after_ms.unwrap_or(0)));
                    }
                    return None;
                }
                let tote = entry
                    .and_then(|e| e.tote.as_deref())
                    .or_else(|| {
                        task.tracking
                            .as_deref()
                            .and_then(|tba| guard.by_tracking.get(tba).map(|s| s.as_ref()))
                    })
                    .map(str::to_owned);
                Some(LiveParcelDetails {
                    id: task.parcel_id.clone(),
                    tote,
                    notes: entry
                        .and_then(|e| e.notes.as_ref())
                        .map(|n| n.to_vec())
                        .unwrap_or_default(),
                    access_codes: entry
                        .and_then(|e| e.access_codes.as_ref())
                        .map(|c| c.to_vec())
                        .unwrap_or_default(),
                })
            })
            .collect();
        LiveStopDetails {
            stop_id: stop_id.to_owned(),
            parcels,
            retry_after_ms,
        }
    }

    /// Updates a cached `LiveRouteDetail` in place with newly fetched details for one stop.
    pub(super) fn fill_stop(stop: &mut LiveStop, stop_details: &LiveStopDetails) -> bool {
        let mut changed = false;
        let by_id: HashMap<&str, &LiveParcelDetails> = stop_details
            .parcels
            .iter()
            .map(|p| (p.id.as_str(), p))
            .collect();
        for parcel in &mut stop.packages {
            if let Some(extra) = by_id.get(parcel.id.as_str())
                && (!parcel.details_loaded
                    || parcel.notes != extra.notes
                    || parcel.access_codes != extra.access_codes
                    || (extra.tote.is_some() && parcel.tote != extra.tote))
            {
                changed = true;
                if extra.tote.is_some() {
                    parcel.tote = extra.tote.clone();
                }
                parcel.notes = extra.notes.clone();
                parcel.access_codes = extra.access_codes.clone();
                parcel.details_loaded = true;
            }
        }
        changed
    }

    pub(super) fn has_room(&self) -> bool {
        self.state.read().expect("shift cache").parcels.len() < MAX_PARCELS
    }

    fn retain_unanswered(&self, tasks: &mut Vec<StopTaskRef>) {
        let state = self.state.read().expect("shift cache");
        tasks.retain(|task| {
            task.query
                .as_ref()
                .is_some_and(|query| !state.parcels.get(query).is_some_and(|entry| entry.fetched))
        });
    }

    // Unlike missing_queries this must include entries under a retry cooldown.
    pub(super) fn confirmed(&self, tasks: &[StopTaskRef]) -> bool {
        let state = self.state.read().expect("shift cache");
        tasks
            .iter()
            .filter_map(|task| task.query.as_ref())
            .all(|query| state.parcels.get(query).is_some_and(|entry| entry.fetched))
    }
}

// Each continuous assignment and load owns its own state. A delayed task batch
// cannot mark a replacement driver's new load complete.
#[derive(Default)]
pub(super) struct Enrichment {
    progress: Mutex<Progress>,
    // Only background work. Never consulted by a request for a specific stop.
    remaining: Mutex<Option<Work>>,
}

pub(super) type Work = (String, Vec<StopTaskRef>);

#[derive(Default)]
enum Progress {
    #[default]
    Pending,
    Deferred(Instant),
    MissingId {
        readiness: Readiness,
        retry: Instant,
    },
    Complete,
}

impl Driver {
    /// A delivery can finish while Cortex is unavailable. Keep its unanswered
    /// lookup only if the new itinerary still assigns it to this same document.
    pub(super) fn remember_route(&self, route: &RouteTaskIndex, shift: &ShiftCache) {
        let active = self.shown.total > self.shown.completed;
        let tasks = || route.stops.values().flatten();
        // A pickup and a delivery can share a trId. Prefer delivery for early
        // tote capture. Pickup notes are still available on demand.
        let drops: HashSet<_> = tasks()
            .filter_map(|t| t.query.as_ref())
            .filter(|q| q.task_type == "DROP_OFF")
            .map(|q| &q.tr_id)
            .collect();
        let pending = {
            let work = self.enrichment.remaining.lock().expect("unfinished tasks");
            let previous: HashSet<_> = work
                .iter()
                .filter(|(id, _)| Some(id) == route.rms_route_id.as_ref())
                .flat_map(|(_, tasks)| tasks.iter().filter_map(|t| t.query.as_ref()))
                .collect();
            tasks()
                .filter(|t| {
                    t.query.as_ref().is_some_and(|q| {
                        previous.contains(q)
                            || (active
                                && !t.delivered
                                && (q.task_type != "PICK_UP" || !drops.contains(&q.tr_id)))
                    })
                })
                .cloned()
                .collect()
        };
        self.enrichment
            .remember(route.rms_route_id.clone(), pending, self.readiness, shift);
    }
}

impl Enrichment {
    pub(super) fn remember(
        &self,
        rms: Option<String>,
        mut pending: Vec<StopTaskRef>,
        readiness: Readiness,
        shift: &ShiftCache,
    ) {
        shift.retain_unanswered(&mut pending);
        let mut work = self.remaining.lock().expect("unfinished tasks");
        if pending.is_empty() {
            *work = None;
            drop(work);
            self.complete();
            return;
        }
        *work = rms.map(|id| (id, pending));
        if work.is_some() {
            // An interactive read may have found the missing ID before the timer.
            self.reopen();
        } else {
            let seconds = if readiness.quiet() { 600 } else { 300 };
            *self.progress.lock().expect("route enrichment") = Progress::MissingId {
                readiness,
                retry: Instant::now() + Duration::from_secs(seconds),
            };
        }
    }

    pub(super) fn has_batch(&self) -> bool {
        self.remaining.lock().expect("unfinished tasks").is_some()
    }

    pub(super) fn remaining(&self, shift: &ShiftCache) -> Option<Work> {
        let mut work = self.remaining.lock().expect("unfinished tasks");
        let (_, tasks) = work.as_mut()?;
        shift.retain_unanswered(tasks);
        work.clone()
    }

    pub(super) fn due(&self, readiness: Readiness) -> bool {
        match *self.progress.lock().expect("route enrichment") {
            Progress::Pending => true,
            Progress::Deferred(at) => Instant::now() >= at,
            // The new poll supplies its own signals even when the previous
            // background read was still completing at publication.
            Progress::MissingId {
                readiness: previous,
                retry,
            } => previous != readiness || Instant::now() >= retry,
            Progress::Complete => false,
        }
    }
    pub(super) fn defer(&self) {
        *self.progress.lock().expect("route enrichment") =
            Progress::Deferred(Instant::now() + Duration::from_secs(300));
    }
    pub(super) fn complete(&self) {
        *self.remaining.lock().expect("unfinished tasks") = None;
        *self.progress.lock().expect("route enrichment") = Progress::Complete;
    }
    pub(super) fn reopen(&self) -> bool {
        let mut status = self.progress.lock().expect("route enrichment");
        if matches!(*status, Progress::Complete | Progress::MissingId { .. }) {
            *status = Progress::Pending;
            return true;
        }
        false
    }
}

#[cfg(test)]
#[path = "../../tests/backend/cache.rs"]
mod tests;
