//! A previous answer is a comparison base only. Never serve it in place of
//! today's fresh read or use it to authorize a stop.
use super::{CACHED_ROUTES, LiveRouteDetail, Roster, RouteTaskIndex, active_day, shape::Driver};
use crate::api::types::LiveRoutePatch;
use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

#[derive(Clone, Copy)]
pub(super) enum Read<'a> {
    Background,
    Opened(Option<&'a str>),
}

#[derive(Clone)]
struct Snapshot {
    detail: Arc<LiveRouteDetail>,
    tasks: Arc<RouteTaskIndex>,
    opened: bool,
    simulated_skip: bool,
}

#[derive(Default)]
pub(super) struct Details(VecDeque<Snapshot>);

impl Details {
    pub(super) fn open(&mut self, id: &str) -> Option<Arc<LiveRouteDetail>> {
        let index = self.0.iter().position(|s| s.detail.id == id)?;
        let mut hit = self.0.remove(index)?;
        hit.opened = true;
        let detail = hit.detail.clone();
        self.0.push_back(hit);
        Some(detail)
    }

    pub(super) fn detail_mut(&mut self, id: &str) -> Option<&mut Arc<LiveRouteDetail>> {
        self.0
            .iter_mut()
            .find(|s| s.detail.id == id)
            .map(|s| &mut s.detail)
    }

    fn insert(&mut self, mut entry: Snapshot) {
        if let Some(previous) = self.0.iter_mut().find(|s| s.detail.id == entry.detail.id) {
            entry.opened |= previous.opened;
            *previous = entry;
            return;
        }
        if self.0.len() == CACHED_ROUTES {
            // Prefer the oldest unviewed entry. A full cache of interactive
            // results still allows tote capture without evicting a viewer.
            match self.0.iter().position(|s| !s.opened) {
                Some(i) => {
                    self.0.remove(i);
                }
                None if entry.opened => {
                    self.0.pop_front();
                }
                None => return,
            }
        }
        self.0.push_back(entry);
    }
}

pub(super) struct Baseline {
    previous: Snapshot,
    candidate: bool,
    expanded: bool,
}

impl Roster {
    pub(super) fn keep_baselines(&mut self, previous: &Self) {
        for snapshot in &previous.cached.lock().expect("live route cache").0 {
            let id = &snapshot.detail.id;
            let Some((old, new)) = previous.driver(id).zip(self.driver(id)) else {
                continue;
            };
            if old.transporter == new.transporter
                && old.shown.assignment_at == new.shown.assignment_at
            {
                let candidate = same_signals(old, new);
                self.before.insert(
                    id.clone(),
                    Baseline {
                        previous: snapshot.clone(),
                        candidate,
                        expanded: candidate && old.signals.is_some() && old.signals == new.signals,
                    },
                );
            }
        }
    }

    pub(super) fn cache_detail(
        &self,
        detail: &Arc<LiveRouteDetail>,
        tasks: Arc<RouteTaskIndex>,
        read: Read<'_>,
        first: bool,
    ) {
        let mut snapshot = Snapshot {
            detail: detail.clone(),
            tasks,
            opened: matches!(read, Read::Opened(_)),
            simulated_skip: false,
        };
        // A second fetch after eviction is not a second refresh opportunity.
        if first && let Some(base) = self.before.get(&detail.id) {
            let comparison = base.compare(read, &snapshot);
            snapshot.simulated_skip = comparison.skip;
            self.shift.compared(comparison);
        }
        self.cached
            .lock()
            .expect("live route cache")
            .insert(snapshot);
    }
}

#[derive(Default)]
pub(super) struct Comparison {
    pub identical: bool,
    pub candidate: bool,
    pub expanded: bool,
    pub refresh: bool,
    pub skip: bool,
    pub routing: bool,
    pub delivery: bool,
    pub issue: bool,
    pub eta: bool,
    pub tote: bool,
}

impl Baseline {
    fn compare(&self, read: Read<'_>, next: &Snapshot) -> Comparison {
        let before = &self.previous;
        let refresh = match read {
            Read::Opened(Some(after)) => {
                before.opened && !after.is_empty() && before.detail.cursor == after
            }
            _ => false,
        };
        let mut result = Comparison {
            identical: before.detail.stops == next.detail.stops,
            candidate: self.candidate,
            expanded: self.expanded,
            refresh,
            // A proposed skip forces a fresh read on the next poll. Always
            // read in reality, even on an exact match, to measure the miss.
            skip: refresh && self.expanded && !before.simulated_skip,
            ..Default::default()
        };
        if !result.skip {
            return result;
        }
        // The map doesn't expose the RMS or trId keys used to fetch a stop.
        // A silent change there matters even when the displayed data matches.
        result.routing = !before.tasks.same_membership(&next.tasks);
        if !result.identical {
            result.classify(&before.detail, &next.detail);
        }
        result
    }
}

impl Comparison {
    fn classify(&mut self, before: &LiveRouteDetail, next: &LiveRouteDetail) {
        // Compare estimates for the same stop even when the sequence changes.
        let stops: HashMap<_, _> = before
            .stops
            .iter()
            .enumerate()
            .map(|(i, stop)| (&stop.id, (i, stop)))
            .collect();
        self.routing |= before.stops.len() != next.stops.len();
        for (i, b) in next.stops.iter().enumerate() {
            let Some(&(index, a)) = stops.get(&b.id) else {
                self.routing = true;
                continue;
            };
            self.routing |= index != i
                || a.number != b.number
                || a.address != b.address
                || a.position != b.position;
            // Match stopState in the map. Only remaining stops fall back to
            // the plan. Completed and issue rows show an execution time.
            self.eta |= a.expected_at != b.expected_at
                || (b.expected_at.is_none()
                    && a.planned_at != b.planned_at
                    && b.packages.iter().any(|p| p.status == "left")
                    && !b.packages.iter().any(|p| p.status == "issue"));
        }
        // Match by task, not position. A rescue can move an otherwise
        // unchanged package while another delivery completes.
        let parcels: HashMap<_, _> = before
            .stops
            .iter()
            .flat_map(|s| &s.packages)
            .map(|p| (&p.id, p))
            .collect();
        for b in next.stops.iter().flat_map(|s| &s.packages) {
            let Some(a) = parcels.get(&b.id) else {
                self.routing = true;
                continue;
            };
            self.routing |= a.address_id != b.address_id
                || a.address != b.address
                || a.planned_position != b.planned_position;
            self.delivery |= (a.status == "delivered") != (b.status == "delivered");
            self.issue |= (a.status == "issue") != (b.status == "issue")
                || (b.status == "issue" && a.reason != b.reason);
            self.tote |= a.tote != b.tote;
        }
    }
}

// Load identity covers routes, rescues and package/location totals. Include
// progress as well. This is a hypothesis to test, never a freshness decision.
fn same_signals(old: &Driver, new: &Driver) -> bool {
    let (a, b) = (&old.shown, &new.shown);
    Arc::ptr_eq(&old.enrichment, &new.enrichment)
        && a.completed == b.completed
        && a.total == b.total
        && a.delivered == b.delivered
        && a.remaining == b.remaining
        && a.issues == b.issues
        && a.primary.pace == b.primary.pace
        && a.finish_at == b.finish_at
}

pub(crate) fn patch(dsp: &str, after: &str, detail: &LiveRouteDetail) -> Option<LiveRoutePatch> {
    let roster = active_day(dsp)?
        .latest
        .lock()
        .expect("live roster")
        .clone()?;
    if after.is_empty()
        || detail.cursor.is_empty()
        || roster.cached(&detail.id)?.cursor != detail.cursor
    {
        return None;
    }
    let base = if after == detail.cursor {
        detail
    } else {
        roster.before.get(&detail.id)?.previous.detail.as_ref()
    };
    if base.cursor != after {
        return None;
    }
    changes(base, detail)
}

fn changes(base: &LiveRouteDetail, detail: &LiveRouteDetail) -> Option<LiveRoutePatch> {
    if base.stops.len() != detail.stops.len() {
        return None;
    }
    let mut patch = LiveRoutePatch {
        id: detail.id.clone(),
        base: base.cursor.clone(),
        cursor: detail.cursor.clone(),
        updated_at: detail.updated_at,
        count: detail.stops.len(),
        changes: Vec::new(),
        estimates: Vec::new(),
    };
    if std::ptr::eq(base, detail) {
        return Some(patch);
    }
    for (i, (old, new)) in base.stops.iter().zip(&detail.stops).enumerate() {
        if old.id != new.id || old.number != new.number {
            return None;
        }
        if old.packages != new.packages
            || old.position != new.position
            || old.planned_at != new.planned_at
            || old.address != new.address
        {
            if patch.changes.len() + 1 >= detail.stops.len() {
                return None;
            }
            patch.changes.push((i, new.clone()));
        } else if old.expected_at != new.expected_at {
            patch.estimates.push((i, new.expected_at));
        }
    }
    Some(patch)
}

#[cfg(test)]
#[path = "../../tests/backend/updates.rs"]
mod tests;
