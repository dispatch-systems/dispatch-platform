//! A previous answer is a comparison base only. Never serve it in place of
//! today's fresh read or use it to authorize a stop.
use super::{LiveRouteDetail, Roster, active_day, shape::Driver};
use crate::api::types::LiveRoutePatch;
use std::sync::Arc;

pub(super) struct Baseline {
    detail: Arc<LiveRouteDetail>,
    candidate: bool,
}

impl Roster {
    pub(super) fn keep_baselines(&mut self, previous: &Self) {
        for detail in previous.cached.lock().expect("live route cache").iter() {
            let Some((old, new)) = previous.driver(&detail.id).zip(self.driver(&detail.id)) else {
                continue;
            };
            if old.transporter == new.transporter
                && old.shown.assignment_at == new.shown.assignment_at
            {
                self.before.insert(
                    detail.id.clone(),
                    Baseline {
                        detail: detail.clone(),
                        candidate: same_signals(old, new),
                    },
                );
            }
        }
    }

    pub(super) fn compare(&self, detail: &LiveRouteDetail) {
        if let Some(before) = self.before.get(&detail.id) {
            self.shift
                .compared(before.candidate, before.detail.stops == detail.stops);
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
        && a.pace == b.pace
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
        roster.before.get(&detail.id)?.detail.as_ref()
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
