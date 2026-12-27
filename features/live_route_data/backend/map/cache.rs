//! Compact shift-scoped in-memory cache for tote labels, customer notes, and access codes.
//!
//! Amazon Cortex clears `bagName` once a driver delivers a package. Capturing totes before
//! delivery and keeping them sticky here preserves tote history for the whole shift with
//! minimal RAM (interned `Arc<str>` tote labels, empty-zero `Option<Arc<[String]>>` notes,
//! bounded entry count) and zero disk growth. Multiple dashboard viewers read concurrently
//! through an `RwLock` without blocking behind Cortex fetches.
use super::shape::StopTaskRef;
use crate::api::types::{LiveParcelDetails, LiveStop, LiveStopDetails};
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

#[derive(Default)]
struct State {
    totes: HashSet<Arc<str>>,
    parcels: HashMap<TaskDetailQuery, Entry>,
    by_tracking: HashMap<String, Arc<str>>,
    snapshotted: HashMap<String, Option<tokio::time::Instant>>,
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
    state: RwLock<State>,
}

impl ShiftCache {
    pub(super) fn clear(&self) {
        let mut guard = self.state.write().expect("shift cache");
        guard.totes.clear();
        guard.parcels.clear();
        guard.by_tracking.clear();
        guard.snapshotted.clear();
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
            .filter_map(|task| task.query.clone())
            .filter(|q| {
                !guard
                    .parcels
                    .get(q)
                    .is_some_and(|e| e.fetched || e.retry_at.is_some_and(|at| at > now))
            })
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
            if !guard.parcels.contains_key(query) && guard.parcels.len() >= MAX_PARCELS {
                complete = false;
                continue;
            }
            let matched = found
                .get(query.tr_id.as_str())
                .copied()
                .flatten()
                .filter(|item| {
                    item.task_type
                        .as_ref()
                        .is_none_or(|kind| kind == &query.task_type)
                });
            let Some(item) = matched else {
                complete = false;
                guard.parcels.entry(query.clone()).or_default().retry_at =
                    Some(tokio::time::Instant::now() + std::time::Duration::from_secs(30));
                continue;
            };
            if let Some(tote) = item.bag.as_deref() {
                guard.set_tote(
                    Some(query.clone()),
                    tracking_by_tr.get(item.tr_id.as_str()).copied(),
                    tote,
                );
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
        let parcels = tasks
            .iter()
            .filter_map(|task| {
                let query = task.query.as_ref()?;
                let entry = guard
                    .parcels
                    .get(query)
                    .or_else(|| extra.as_ref()?.parcels.get(query));
                if !entry.is_some_and(|e| e.fetched) {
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
        }
    }

    /// Updates a cached `LiveRouteDetail` in place with newly fetched details for one stop.
    pub(super) fn fill_stop(stop: &mut LiveStop, stop_details: &LiveStopDetails) {
        let by_id: HashMap<&str, &LiveParcelDetails> = stop_details
            .parcels
            .iter()
            .map(|p| (p.id.as_str(), p))
            .collect();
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

    pub(super) fn needs_snapshot(&self, itinerary_id: &str) -> bool {
        let guard = self.state.read().expect("shift cache");
        guard.parcels.len() < MAX_PARCELS
            && match guard.snapshotted.get(itinerary_id) {
                None => true,
                Some(Some(retry)) => tokio::time::Instant::now() >= *retry,
                Some(None) => false,
            }
    }

    pub(super) fn defer(&self, itinerary_id: &str) {
        let retry = tokio::time::Instant::now() + std::time::Duration::from_secs(300);
        self.state
            .write()
            .expect("shift cache")
            .snapshotted
            .insert(itinerary_id.to_owned(), Some(retry));
    }

    pub(super) fn mark_snapshotted(&self, itinerary_id: &str) {
        self.state
            .write()
            .expect("shift cache")
            .snapshotted
            .insert(itinerary_id.to_owned(), None);
    }
}

#[cfg(test)]
#[path = "../../tests/backend/cache.rs"]
mod tests;
