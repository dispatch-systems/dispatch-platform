//! A map refresh can keep stop facts, never authority to read package information.
//! Current rows share the task index's lifetime and borrow tracking and cached
//! extras only for the selected stop. No provider, viewer lease or route opening.
use super::{RouteTaskIndex, ShiftCache};
use crate::api::types::{
    LiveMapStop, LiveParcel, LivePoint, LivePopupParcel, LiveRouteDetail, LiveStop, LiveStopSummary,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

fn scan_feet(stop: &LiveStop, parcel: &LiveParcel) -> Option<f64> {
    if parcel.task.as_deref() == Some("PICK_UP") || !matches!(parcel.status, "delivered" | "issue")
    {
        return None;
    }
    let planned = parcel
        .planned_position
        .as_ref()
        .or(stop.position.as_ref())?;
    let actual = parcel.position.as_ref()?;
    let valid = |p: &LivePoint| p.latitude != 0.0 || p.longitude != 0.0;
    if !valid(planned) || !valid(actual) {
        return None;
    }
    let lat = ((actual.latitude - planned.latitude).to_radians() / 2.0).sin();
    let lng = ((actual.longitude - planned.longitude).to_radians() / 2.0).sin();
    let h = lat * lat
        + planned.latitude.to_radians().cos() * actual.latitude.to_radians().cos() * lng * lng;
    Some(2.0 * 20_902_231.0 * h.sqrt().min(1.0).asin())
}

fn location<'a>(stop: &'a LiveStop, parcel: &'a LiveParcel) -> &'a str {
    parcel
        .address
        .as_deref()
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .or(stop.address.as_deref())
        .unwrap_or_default()
}

// Match stopLocations on the open route. Distinct doors can share an address.
fn location_key<'a>(stop: &LiveStop, parcel: &'a LiveParcel) -> (Option<&'a str>, Option<String>) {
    let id = parcel
        .address_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    (
        id,
        id.is_none()
            .then(|| location(stop, parcel).trim().to_lowercase()),
    )
}

pub(super) fn summary(stop: &LiveStop, marker: &LiveMapStop) -> LiveStopSummary {
    let packages = &stop.packages;
    let locations = if packages.len() < 2 {
        packages.len()
    } else {
        packages
            .iter()
            .map(|p| location_key(stop, p))
            .collect::<HashSet<_>>()
            .len()
    };
    LiveStopSummary {
        count: packages.len(),
        locations,
        animal: packages.iter().any(|p| p.animal),
        feet: packages
            .iter()
            .filter_map(|p| scan_feet(stop, p))
            .reduce(f64::max),
        planned_at: stop.planned_at,
        expected_at: stop.expected_at,
        executed_at: packages
            .iter()
            .filter(|p| match (marker.state, marker.pickup) {
                ("issue", _) => p.status == "issue",
                (_, Some(true)) => p.status == "picked_up",
                _ => p.status == "delivered" && p.task.as_deref() != Some("PICK_UP"),
            })
            .filter_map(|p| p.executed_at)
            .max(),
    }
}

struct Parcel {
    aid: Option<Box<str>>,
    status: &'static str,
    reason: Option<Box<str>>,
    location: Option<Box<str>>,
}

struct Rows {
    facts: Arc<[LiveStopSummary]>,
    stops: Box<[Box<[Parcel]>]>,
}

pub(super) struct CurrentRoute {
    pub(super) tasks: Arc<RouteTaskIndex>,
    // The exact summary allocation links these rows to one itinerary read,
    // even if the map cursor, stop order and driver did not change.
    rows: Option<Rows>,
}

impl CurrentRoute {
    pub(super) fn new(
        tasks: Arc<RouteTaskIndex>,
        detail: &LiveRouteDetail,
        facts: Option<Arc<[LiveStopSummary]>>,
    ) -> Self {
        let rows = facts.map(|facts| {
            let rows = detail
                .stops
                .iter()
                .zip(facts.iter())
                .map(|(stop, fact)| {
                    let mut labels = HashMap::new();
                    stop.packages
                        .iter()
                        .map(|p| Parcel {
                            aid: p.driver_aid.as_deref().map(Into::into),
                            // A delivery scanned onto the van is still outstanding.
                            status: if p.status == "picked_up"
                                && p.task.as_deref() != Some("PICK_UP")
                            {
                                "left"
                            } else {
                                p.status
                            },
                            reason: p.reason.as_deref().map(Into::into),
                            location: (fact.locations > 1).then(|| {
                                let next = labels.len() + 1;
                                let (index, address) = labels
                                    .entry(location_key(stop, p))
                                    .or_insert_with(|| (next, location(stop, p)));
                                format!("{index} · {address}").into()
                            }),
                        })
                        .collect()
                })
                .collect();
            Rows { facts, stops: rows }
        });
        Self { tasks, rows }
    }

    pub(super) fn packages(
        &self,
        facts: &Arc<[LiveStopSummary]>,
        index: usize,
        id: &str,
        shift: &ShiftCache,
    ) -> Option<Vec<LivePopupParcel>> {
        let rows = self.rows.as_ref()?;
        if !Arc::ptr_eq(&rows.facts, facts) {
            return None;
        }
        let tasks = self.tasks.stops.get(id)?;
        let row = rows.stops.get(index)?;
        if row.len() != tasks.len() {
            return None;
        }
        Some(
            row.iter()
                .zip(tasks)
                .map(|(p, task)| {
                    let extra = shift.lookup(task.query.as_ref(), task.tracking.as_deref());
                    LivePopupParcel {
                        tracking: task.tracking.clone(),
                        driver_aid: p.aid.as_deref().map(str::to_owned),
                        status: p.status,
                        reason: p.reason.as_deref().map(str::to_owned),
                        location: p.location.as_deref().map(str::to_owned),
                        tote: extra.tote,
                        notes: extra.notes,
                        access_codes: extra.access_codes,
                    }
                })
                .collect(),
        )
    }
}
