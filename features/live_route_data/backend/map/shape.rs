//! Project only what the current map needs. Neither an execution scan nor a stop's
//! address tells us where the driver is now.
use crate::api::types::{
    LiveDriver, LiveIssueKind, LiveParcel, LivePoint, LiveRouteDetail, LiveStop,
};
use dispatch_core::{Result, db::Store};
use dispatch_cortex::{
    discovery::Scope,
    routes::{ItineraryCapture, Lists, listed},
};
use dispatch_routes::{LiveItineraryStop, LiveItineraryTask, live_stops, stamp, work_phone_digits};
use dispatch_vans_contract as fleet;
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use super::ShiftCache;

impl LivePoint {
    pub(super) fn at(latitude: f64, longitude: f64) -> Option<Self> {
        ((-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)).then_some(
            Self {
                latitude,
                longitude,
            },
        )
    }

    fn last(person: &Value, now: i64) -> Option<(Self, Option<i64>)> {
        let point = &person["lastLocation"];
        let coords = Self::at(point["latitude"].as_f64()?, point["longitude"].as_f64()?)?;
        if coords.latitude == 0.0 && coords.longitude == 0.0 {
            return None;
        }
        let at = match point.get("epochTimestamp") {
            None | Some(Value::Null) => None,
            Some(value) => Some(stamp(value).filter(|&at| super::gps::recent(at, now))?),
        };
        Some((coords, at))
    }
}

fn text(value: &Value) -> Option<String> {
    let s = value.as_str()?.trim();
    (!s.is_empty() && s.len() <= 512).then(|| s.to_owned())
}

fn count(value: &Value) -> Option<i32> {
    i32::try_from(value.as_u64()?).ok()
}

pub(super) fn matches_scope(row: &Value, scope: &Scope) -> bool {
    (row["companyId"].is_null() || row["companyId"] == scope.provider)
        && (row["serviceAreaId"].is_null() || row["serviceAreaId"] == scope.service_area_id)
}

/// A repeated key cannot identify a driver's location or itinerary unambiguously.
pub(super) fn unique<'a>(list: &'a Value, key: &str) -> HashMap<&'a str, Option<&'a Value>> {
    let mut found = HashMap::new();
    for row in list.as_array().into_iter().flatten() {
        if let Some(id) = row[key].as_str() {
            found
                .entry(id)
                .and_modify(|record| *record = None)
                .or_insert(Some(row));
        }
    }
    found
}

fn person<'a>(
    records: &HashMap<&str, Option<&'a Value>>,
    transporter: &str,
    scope: &Scope,
) -> Option<&'a Value> {
    records
        .get(transporter)
        .copied()
        .flatten()
        .filter(|p| matches_scope(p, scope))
}

// Package membership changes independently of GPS and delivery progress. A
// grouped stop can split or merge without changing the parcels on the truck.
#[derive(PartialEq)]
struct Load {
    packages: Option<i32>,
    locations: Option<i32>,
    stops_without_package_count: Option<i32>,
    routes: Vec<String>,
    rescues: Value,
}
impl Load {
    fn from(row: &Value) -> Self {
        let mut routes: Vec<_> = row["routes"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| text(&r["routeId"]))
            .chain(
                row["routeCodes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(text),
            )
            .chain(text(&row["routeCode"]))
            .collect();
        routes.sort_unstable();
        routes.dedup();
        let packages = count(&row["totalPackages"]);
        Self {
            packages,
            locations: count(&row["totalLocations"]),
            stops_without_package_count: if packages.is_none() {
                count(&row["stopProgress"]["total"])
            } else {
                None
            },
            routes,
            rescues: row["rescueActions"].clone(),
        }
    }
}

// Track readiness independently of the retry interval. A first event can
// arrive after the wave window opened, while both delays are five minutes.
// Compare presence rather than changing timestamps to avoid retrying on
// every delivery or projected finish update.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Readiness {
    wave: Option<i64>,
    early: bool,
    waiting: bool,
    departure: bool,
    projection: bool,
    driver_event: bool,
    task_event: bool,
    stop_event: bool,
    idle: bool,
}

impl Readiness {
    fn from(row: &Value, now: i64) -> Self {
        let wave = stamp(&row["waveStartTime"]);
        let progress = &row["stopProgress"];
        Self {
            wave,
            early: wave.is_some_and(|at| (300_001..=86_400_000).contains(&at.saturating_sub(now))),
            waiting: row["executionStatus"] == "NOT_DEPARTED",
            departure: !row["transporterTimeAttributes"]["actualDepartureTime"].is_null(),
            projection: !row["projectedCompletionTime"].is_null(),
            driver_event: !row["lastDriverEventTime"].is_null(),
            task_event: !row["latestTaskExecutionTime"].is_null(),
            stop_event: !row["lastStopExecutionTime"].is_null(),
            idle: count(&row["completedLocations"]) == Some(0)
                && count(&progress["completed"]) == Some(0)
                && count(&progress["inProgress"]) == Some(0)
                && count(&row["packageSummary"]["REMAINING"]).is_some_and(|n| n > 0)
                && row["packageSummary"].as_object().is_some_and(|packages| {
                    packages
                        .iter()
                        .all(|(k, v)| k == "REMAINING" || count(v) == Some(0))
                })
                && row["rescueActions"].as_array().is_some_and(Vec::is_empty),
        }
    }

    pub(super) fn quiet(self) -> bool {
        self.early
            && self.waiting
            && self.idle
            && !self.departure
            && !self.projection
            && !self.driver_event
            && !self.task_event
            && !self.stop_event
    }
}

// Only make a prediction when the key events and counts are known. Keep
// individual categories because a return can replace a missing package.
fn activity(row: &Value) -> Option<Vec<Value>> {
    for field in [
        "latestTaskExecutionTime",
        "lastDriverEventTime",
        "lastStopExecutionTime",
    ] {
        stamp(&row[field])?;
    }
    for field in ["completedLocations", "totalLocations", "totalPackages"] {
        count(&row[field])?;
    }
    count(&row["packageSummary"]["REMAINING"])?;
    count(&row["stopProgress"]["completed"])?;
    count(&row["stopProgress"]["total"])?;
    row["executionStatus"].as_str()?;
    Some(
        [
            "latestTaskExecutionTime",
            "lastDriverEventTime",
            "lastStopExecutionTime",
            "lastStopExecutionType",
            "completedLocations",
            "completedGroupStops",
            "executionStatus",
            "progressStatus",
            "packageSummary",
            "stopProgress",
            "routePauseStatus",
            "routePauseEvents",
            "sequenceEditInfo",
            "stopsImpacted",
            "packagesImpacted",
            "waveStartTime",
        ]
        .into_iter()
        .map(|field| row[field].clone())
        .collect(),
    )
}

pub(super) struct Driver {
    load: Load,
    pub readiness: Readiness,
    pub signals: Option<Vec<Value>>,
    pub package_summary: Value,
    pub enrichment: Arc<super::cache::Enrichment>,
    pub transporter: String,
    vin: Option<String>,
    pub shown: LiveDriver,
}

/// Only held until publication, when the previous assignment's observations are known.
pub(super) struct ListFixes {
    pub id: String,
    pub candidates: [Option<(LivePoint, Option<i64>)>; 2],
}

pub(super) fn drivers(lists: &Lists) -> (Vec<Driver>, Vec<ListFixes>) {
    let (scope, list) = (&lists.scope, &lists.summaries);
    let summaries = unique(&list["itinerarySummaries"], "itineraryId");
    let people = unique(&list["transporters"], "transporterId");
    let assigned = unique(&lists.route_summaries["transporters"], "transporterId");
    let mut fixes = Vec::new();
    let drivers = listed(list, scope)
        .into_iter()
        .filter_map(|(id, transporter)| {
            let row = summaries.get(id.as_str()).copied().flatten()?;
            if row["companyId"] != scope.provider
                || !matches_scope(row, scope)
                || matches!(id.as_str(), "." | "..")
            {
                return None;
            }
            let driver = person(&people, &transporter, scope).unwrap_or(&Value::Null);
            let candidates = [
                LivePoint::last(driver, lists.finished_at),
                person(&assigned, &transporter, scope)
                    .and_then(|row| LivePoint::last(row, lists.finished_at)),
            ];
            if candidates.iter().any(Option::is_some) {
                fixes.push(ListFixes {
                    id: id.clone(),
                    candidates,
                });
            }
            let name = [text(&driver["firstName"]), text(&driver["lastName"])]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" ");
            let completed = count(&row["stopProgress"]["completed"]);
            let planned = count(&row["plannedCompletedStops"]);
            let packages = &row["packageSummary"];
            let total = count(&row["totalPackages"]).unwrap_or(0);
            let delivered = count(&packages["DELIVERED"]).unwrap_or(0);
            // Cortex categories are counts of exceptions. A reattempt can still be remaining.
            let issues = [
                "UNDELIVERABLE",
                "REATTEMPTABLE",
                "MISSING",
                "RETURNED",
                "PICKUP_FAILED",
                "LOST",
                "DAMAGED",
                "REJECTED",
                "NOT_DELIVERED",
                "BACK_TO_ORIGIN",
                "DELIVERY_ATTEMPTED",
            ]
            .into_iter()
            .filter_map(|key| count(&packages[key]))
            .fold(0i32, i32::saturating_add);
            let remaining = count(&packages["REMAINING"]).unwrap_or_else(|| {
                (total - delivered)
                    .saturating_sub(count(&packages["UNDELIVERABLE"]).unwrap_or(0))
                    .max(0)
            });
            Some(Driver {
                load: Load::from(row),
                readiness: Readiness::from(row, lists.finished_at),
                signals: activity(row),
                package_summary: packages.clone(),
                enrichment: Arc::default(),
                transporter,
                vin: text(&row["vinNumber"])
                    .filter(|vin| vin.len() <= 128)
                    .map(|vin| vin.to_uppercase()),
                shown: LiveDriver {
                    id,
                    assignment_at: lists.finished_at,
                    name,
                    route: text(&row["routeCode"]),
                    van: None,
                    phone: driver["workPhoneNumber"]
                        .as_str()
                        .and_then(work_phone_digits),
                    position: None,
                    last_known: None,
                    pace: if row["executionStatus"] == "COMPLETE" {
                        Some("COMPLETE".into())
                    } else {
                        text(&row["progressStatus"])
                    },
                    delta: completed.zip(planned).map(|(done, planned)| done - planned),
                    completed: completed.unwrap_or(0),
                    total: count(&row["stopProgress"]["total"]).unwrap_or(0),
                    packages: total,
                    delivered,
                    remaining,
                    issues,
                    position_at: None,
                    finish_at: stamp(&row["projectedCompletionTime"]),
                },
            })
        })
        .collect();
    (drivers, fixes)
}

impl Driver {
    pub fn inherit_enrichment(&mut self, previous: &Self) {
        if self.load == previous.load {
            self.enrichment = previous.enrichment.clone();
        }
    }

    pub fn id(&self) -> &str {
        &self.shown.id
    }
}

pub(super) fn vans_available(db: &Store, dsp: &str) -> Result<bool> {
    Ok(fleet::for_dsp(db, dsp)?.is_some())
}

pub(super) fn without_vans(drivers: &[Driver]) -> Vec<LiveDriver> {
    drivers.iter().map(|driver| driver.shown.clone()).collect()
}

/// Look up the DSP's own names only while its fleet is available. No VIN leaves this lookup.
pub(super) fn shown(db: &Store, dsp: &str, drivers: &[Driver]) -> Result<Vec<LiveDriver>> {
    let mut names = HashMap::new();
    if let Some(fleet) = fleet::for_dsp(db, dsp)? {
        let vins: Vec<_> = drivers.iter().filter_map(|d| d.vin.clone()).collect();
        for batch in vins.chunks(fleet::MOST_VINS) {
            for van in fleet.vans(db, dsp, batch)? {
                names.insert(van.vin, van.name);
            }
        }
    }
    Ok(drivers
        .iter()
        .map(|driver| LiveDriver {
            van: driver.vin.as_ref().and_then(|vin| names.get(vin)?.clone()),
            ..driver.shown.clone()
        })
        .collect())
}

#[derive(Clone)]
pub(super) struct StopTaskRef {
    pub parcel_id: String,
    pub query: Option<dispatch_cortex::routes::TaskDetailQuery>,
    pub tracking: Option<String>,
    pub delivered: bool,
}

pub(super) struct ShapedDetail {
    pub capture: ItineraryCapture,
    pub detail: LiveRouteDetail,
    pub rms_route_id: Option<String>,
    pub stop_tasks: HashMap<String, Vec<StopTaskRef>>,
}

fn parcel_status(
    state: Option<&str>,
    execution: Option<&str>,
    reason: Option<&str>,
) -> (&'static str, Option<LiveIssueKind>) {
    use LiveIssueKind::*;
    // A successful reattempt supersedes any earlier failure. A missing scan can
    // be the context on several different failed task states.
    let kind = match state {
        Some("DELIVERED") => return ("delivered", None),
        Some("PICKED_UP") => return ("picked_up", None),
        Some("YOU_ARE_NEXT" | "PENDING_PICKUP") => return ("left", None),
        Some("MISSING" | "LOST") => Missing,
        _ if matches!(
            reason,
            Some("OBJECT_MISSING" | "MISSING" | "PACKAGE_MISSING")
        ) =>
        {
            Missing
        }
        Some("REATTEMPTABLE" | "DELIVERY_ATTEMPTED") => Reattemptable,
        Some("NOT_DELIVERED" | "UNDELIVERABLE" | "REJECTED" | "DAMAGED") => Undeliverable,
        Some("BACK_TO_ORIGIN" | "RETURNED" | "RETURNED_TO_STATION") => Returned,
        Some("PICKUP_FAILED") => PickupFailed,
        Some("FAILED" | "CANCELLED" | "CANCELED") => Other,
        _ if matches!(execution, Some("ATTEMPTED" | "COMPLETE" | "FAILED")) => Other,
        _ => return ("left", None),
    };
    ("issue", Some(kind))
}

fn animal_present(dog_risk: Option<&str>) -> bool {
    dog_risk.is_some_and(|risk| {
        let trimmed = risk.trim();
        !trimmed.is_empty()
            && !trimmed.eq_ignore_ascii_case("NONE")
            && !trimmed.eq_ignore_ascii_case("NO_DOG")
    })
}

fn parcel(
    live: LiveItineraryTask,
    stop_address: Option<&str>,
    stop_position: Option<&LivePoint>,
    shift: &ShiftCache,
) -> (LiveParcel, StopTaskRef) {
    let task = live.task;
    let (status, exception) = parcel_status(
        task.task_state.as_deref(),
        task.execution_status.as_deref(),
        task.state_context.as_deref(),
    );
    let query = live
        .tr_id
        .map(|tr_id| dispatch_cortex::routes::TaskDetailQuery {
            tr_id,
            task_type: task.task_type.clone().unwrap_or_else(|| "DROP_OFF".into()),
        });
    if let Some(container) = live.container.as_deref() {
        shift.record_tote(query.clone(), task.tracking_id.as_deref(), container);
    }
    let cached = shift.lookup(query.as_ref(), task.tracking_id.as_deref());
    let tote = live.container.or(cached.tote);
    let details_loaded = cached.fetched || query.is_none();
    let task_ref = StopTaskRef {
        parcel_id: task.task_id.clone(),
        query,
        tracking: task.tracking_id.clone(),
        delivered: status == "delivered",
    };
    let planned_position = live
        .planned_latitude
        .zip(live.planned_longitude)
        .and_then(|(lat, lng)| LivePoint::at(lat, lng))
        .or_else(|| stop_position.cloned());
    let reason = task
        .state_context
        .filter(|v| v != "NONE")
        .or_else(|| exception.and(task.task_state));
    let parcel = LiveParcel {
        id: task.task_id,
        tracking: task.tracking_id,
        address_id: task.address_id,
        address: live.address.or_else(|| stop_address.map(str::to_owned)),
        planned_position,
        driver_aid: live.driver_aid,
        tote,
        notes: cached.notes,
        access_codes: cached.access_codes,
        animal: animal_present(live.dog_risk.as_deref()),
        details_loaded,
        status,
        exception,
        reason,
        start_at: task.window_start_at,
        end_at: task.window_end_at,
        executed_at: task.executed_at,
        position: task
            .latitude
            .zip(task.longitude)
            .and_then(|(lat, lng)| LivePoint::at(lat, lng)),
        task: task.task_type,
    };
    (parcel, task_ref)
}

// A confirmed station can include empty UNKNOWN placeholders alongside the
// pickups. Keep a mixed stop if any other task could be a real delivery.
fn pickup_only(stop: &LiveItineraryStop) -> bool {
    let mut pickup = false;
    for live in &stop.tasks {
        let task = &live.task;
        match task.task_type.as_deref() {
            Some("PICK_UP") => pickup = true,
            Some("UNKNOWN")
                if stop.dispatch_stop == Some(true)
                    && task.tracking_id.is_none()
                    && task.task_state.is_none()
                    && task.execution_status.is_none()
                    && task.state_context.is_none() => {}
            _ => return false,
        }
    }
    pickup
}

// Sequence numbers can repeat at the origin. PICKED_UP alone also appears
// on pending deliveries, so only consider pickup tasks.
fn loadout(stops: &[LiveItineraryStop]) -> Option<usize> {
    let first = stops.iter().position(|s| !s.tasks.is_empty())?;
    let mut opening = stops.iter().enumerate().filter(|(index, s)| {
        (s.stop.sequence.is_some_and(|n| n == 0 || n == 1)
            || (s.stop.sequence.is_none() && *index == first))
            && pickup_only(s)
    });
    if let Some((index, _)) = opening.clone().find(|(_, s)| s.dispatch_stop == Some(true)) {
        return Some(index);
    }
    // Older itineraries omit the flag. Require distinct packages from the
    // same bulk pickup to appear again as deliveries on this route.
    let (index, pickup) = opening.find(|(_, s)| s.dispatch_stop.is_none() && s.tasks.len() > 1)?;
    let mut tracking: HashSet<_> = pickup
        .tasks
        .iter()
        .filter_map(|t| t.task.tracking_id.as_deref())
        .collect();
    let matched = stops
        .iter()
        .flat_map(|s| &s.tasks)
        .filter(|t| t.task.task_type.as_deref() == Some("DROP_OFF"))
        .filter_map(|t| t.task.tracking_id.as_deref())
        .filter(|id| tracking.remove(id))
        .take(2)
        .count();
    (matched == 2).then_some(index)
}

pub(super) fn detail(
    capture: ItineraryCapture,
    at: i64,
    shift: &ShiftCache,
) -> Result<ShapedDetail> {
    let mut itinerary = live_stops(&capture)?;
    let origin = loadout(&itinerary.stops);
    if let Some(index) = origin {
        // A bag label may only be available at loadout. Preserve that evidence
        // for the delivery without sending the duplicate parcels to the map.
        for live in itinerary.stops.remove(index).tasks {
            if let Some(tote) = live.container {
                shift.record_tote(None, live.task.tracking_id.as_deref(), &tote);
            }
        }
    }
    let mut stop_tasks = HashMap::new();
    // A station return mirrors the exception at the delivery address. Keep
    // customer return pickups and mixed stops, without a second issue at the depot.
    for stop in &mut itinerary.stops {
        if stop.dispatch_stop == Some(true) {
            stop.tasks.retain(|p| {
                p.task.task_type.as_deref() != Some("RETURN")
                    && p.task.task_state.as_deref() != Some("PICKUP_FAILED")
            });
        }
    }
    let stops = itinerary
        .stops
        .into_iter()
        .filter(|stop| !stop.tasks.is_empty())
        .enumerate()
        .map(|(index, live_stop)| {
            let stop = live_stop.stop;
            let position = stop
                .address
                .as_ref()
                .and_then(|a| LivePoint::at(a.latitude?, a.longitude?));
            let address = stop.address.and_then(|a| a.address1);
            let mut packages = Vec::with_capacity(live_stop.tasks.len());
            let mut refs = Vec::with_capacity(live_stop.tasks.len());
            for live_task in live_stop.tasks {
                let (p, r) = parcel(live_task, address.as_deref(), position.as_ref(), shift);
                packages.push(p);
                refs.push(r);
            }
            stop_tasks.insert(stop.stop_id.clone(), refs);
            LiveStop {
                id: stop.stop_id,
                number: if origin.is_some() {
                    index as i32 + 1
                } else {
                    stop.sequence
                        .and_then(|n| i32::try_from(n).ok())
                        .unwrap_or(index as i32 + 1)
                },
                address,
                position,
                planned_at: stop.planned_start_at,
                expected_at: live_stop.expected_at,
                packages,
            }
        })
        .collect();
    Ok(ShapedDetail {
        detail: LiveRouteDetail {
            cursor: dispatch_core::foundation::crypto::id("route")?,
            id: capture.id.clone(),
            updated_at: Some(at),
            stops,
        },
        capture,
        rms_route_id: itinerary.rms_route_id,
        stop_tasks,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/shape.rs"]
mod tests;
