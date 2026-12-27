//! Compact shift-scoped in-memory cache for tote labels, customer notes, and access codes.
//!
//! Amazon Cortex clears `bagName` once a driver delivers a package. Capturing totes before
//! delivery and keeping them sticky here preserves tote history for the whole shift with
//! minimal RAM (interned `Arc<str>` tote labels, empty-zero `Option<Arc<[String]>>` notes,
//! bounded entry count) and zero disk growth. Multiple dashboard viewers read concurrently
//! through an `RwLock` without blocking behind Cortex fetches.
use super::shape::StopTaskRef;
use crate::api::types::{LiveParcelDetails, LiveRouteDetail, LiveStopDetails};
use dispatch_cortex::routes::{TaskDetail, TaskDetailQuery};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, RwLock},
};

/// Upper bound on cached parcels per DSP shift (~120 routes × 250 pkgs).
const MAX_PARCELS: usize = 32_768;

#[derive(Clone, Default)]
struct Entry {
    tote: Option<Arc<str>>,
    notes: Option<Arc<[String]>>,
    access_codes: Option<Arc<[String]>>,
    fetched: bool,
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

#[derive(Default)]
struct State {
    day: String,
    revision: i64,
    totes: HashSet<Arc<str>>,
    parcels: HashMap<String, Entry>,
    by_tracking: HashMap<String, Arc<str>>,
    snapshotted: HashSet<String>,
    routes: HashMap<String, RouteTaskIndex>,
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

    fn set_tote(&mut self, tr_id: Option<&str>, tracking: Option<&str>, raw: &str) {
        let Some(tote) = self.intern_tote(raw) else {
            return;
        };
        if let Some(tr) = tr_id.filter(|s| !s.is_empty())
            && (self.parcels.contains_key(tr) || self.parcels.len() < MAX_PARCELS)
        {
            self.parcels.entry(tr.to_owned()).or_default().tote = Some(tote.clone());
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
    state: RwLock<State>,
}

impl ShiftCache {
    /// Clears all shift data whenever a new day starts or the Cortex connection changes.
    pub(super) fn sync_shift(&self, day: &str, revision: i64) {
        {
            let guard = self.state.read().expect("shift cache");
            if guard.day == day && guard.revision == revision {
                return;
            }
        }
        let mut guard = self.state.write().expect("shift cache");
        if guard.day != day || guard.revision != revision {
            *guard = State {
                day: day.to_owned(),
                revision,
                ..State::default()
            };
        }
    }

    pub(super) fn clear(&self) {
        let mut guard = self.state.write().expect("shift cache");
        guard.totes.clear();
        guard.parcels.clear();
        guard.by_tracking.clear();
        guard.snapshotted.clear();
        guard.routes.clear();
    }

    pub(super) fn record_tote(&self, tr_id: Option<&str>, tracking: Option<&str>, raw: &str) {
        let mut guard = self.state.write().expect("shift cache");
        guard.set_tote(tr_id, tracking, raw);
    }

    pub(super) fn lookup(&self, tr_id: Option<&str>, tracking: Option<&str>) -> ParcelSnapshot {
        let guard = self.state.read().expect("shift cache");
        let entry = tr_id.and_then(|id| guard.parcels.get(id));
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

    pub(super) fn remember_route(
        &self,
        itinerary_id: &str,
        rms_route_id: Option<String>,
        stops: HashMap<String, Vec<StopTaskRef>>,
    ) {
        let mut guard = self.state.write().expect("shift cache");
        guard.routes.insert(
            itinerary_id.to_owned(),
            RouteTaskIndex {
                rms_route_id,
                stops,
            },
        );
    }

    pub(super) fn route_stop_tasks(
        &self,
        itinerary_id: &str,
        stop_id: &str,
    ) -> Option<(Option<String>, Vec<StopTaskRef>)> {
        let guard = self.state.read().expect("shift cache");
        let route = guard.routes.get(itinerary_id)?;
        let tasks = route.stops.get(stop_id)?;
        Some((route.rms_route_id.clone(), tasks.clone()))
    }

    /// Queries for tasks on `tasks` that have not yet been fetched from `trDetails`.
    pub(super) fn missing_queries(&self, tasks: &[StopTaskRef]) -> Vec<TaskDetailQuery> {
        let guard = self.state.read().expect("shift cache");
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for task in tasks {
            let Some(tr_id) = task.tr_id.as_deref() else {
                continue;
            };
            if guard.parcels.get(tr_id).is_some_and(|e| e.fetched) {
                continue;
            }
            if seen.insert(tr_id) {
                out.push(TaskDetailQuery {
                    tr_id: tr_id.to_owned(),
                    task_type: task.task_type.clone(),
                });
            }
        }
        out
    }

    /// Merges `details` from `trDetails` into the shift cache.
    /// Existing tote labels are sticky: a `None` bag returned after delivery never erases
    /// a tote captured earlier in the shift.
    pub(super) fn record_details(
        &self,
        requested: &[TaskDetailQuery],
        details: &[TaskDetail],
        tracking_by_tr: &HashMap<&str, &str>,
    ) {
        let mut guard = self.state.write().expect("shift cache");
        for item in details {
            if !guard.parcels.contains_key(&item.tr_id) && guard.parcels.len() >= MAX_PARCELS {
                continue;
            }
            let interned = item.bag.as_deref().and_then(|b| guard.intern_tote(b));
            if let (Some(tote), Some(&tba)) = (&interned, tracking_by_tr.get(item.tr_id.as_str()))
                && (guard.by_tracking.contains_key(tba) || guard.by_tracking.len() < MAX_PARCELS)
            {
                guard.by_tracking.insert(tba.to_owned(), tote.clone());
            }
            let entry = guard.parcels.entry(item.tr_id.clone()).or_default();
            if let Some(tote) = interned {
                entry.tote = Some(tote);
            }
            if !item.notes.is_empty() {
                entry.notes = Some(Arc::from(item.notes.as_slice()));
            }
            if !item.access_codes.is_empty() {
                entry.access_codes = Some(Arc::from(item.access_codes.as_slice()));
            }
            entry.fetched = true;
        }
        // Mark requested tasks that returned no detail record as fetched so repeated opens
        // do not re-query Cortex for the same empty task.
        for req in requested {
            if guard.parcels.contains_key(&req.tr_id) || guard.parcels.len() < MAX_PARCELS {
                guard.parcels.entry(req.tr_id.clone()).or_default().fetched = true;
            }
        }
    }

    pub(super) fn stop_details(&self, stop_id: &str, tasks: &[StopTaskRef]) -> LiveStopDetails {
        let guard = self.state.read().expect("shift cache");
        let parcels = tasks
            .iter()
            .map(|task| {
                let entry = task.tr_id.as_deref().and_then(|id| guard.parcels.get(id));
                let tote = entry
                    .and_then(|e| e.tote.as_deref())
                    .or_else(|| {
                        task.tracking
                            .as_deref()
                            .and_then(|tba| guard.by_tracking.get(tba).map(|s| s.as_ref()))
                    })
                    .map(str::to_owned);
                LiveParcelDetails {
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
                }
            })
            .collect();
        LiveStopDetails {
            stop_id: stop_id.to_owned(),
            parcels,
        }
    }

    /// Updates a cached `LiveRouteDetail` in place with newly fetched details for one stop.
    pub(super) fn apply_stop_details(
        detail: &LiveRouteDetail,
        stop_details: &LiveStopDetails,
    ) -> LiveRouteDetail {
        let by_id: HashMap<&str, &LiveParcelDetails> = stop_details
            .parcels
            .iter()
            .map(|p| (p.id.as_str(), p))
            .collect();
        let mut updated = detail.clone();
        if let Some(stop) = updated
            .stops
            .iter_mut()
            .find(|s| s.id == stop_details.stop_id)
        {
            for parcel in &mut stop.packages {
                if let Some(extra) = by_id.get(parcel.id.as_str()) {
                    if extra.tote.is_some() {
                        parcel.tote = extra.tote.clone();
                    }
                    parcel.notes = extra.notes.clone();
                    parcel.access_codes = extra.access_codes.clone();
                    parcel.details_loaded = true;
                }
            }
        }
        updated
    }

    pub(super) fn needs_snapshot(&self, itinerary_id: &str) -> bool {
        !self
            .state
            .read()
            .expect("shift cache")
            .snapshotted
            .contains(itinerary_id)
    }

    pub(super) fn mark_snapshotted(&self, itinerary_id: &str) {
        self.state
            .write()
            .expect("shift cache")
            .snapshotted
            .insert(itinerary_id.to_owned());
    }
}
