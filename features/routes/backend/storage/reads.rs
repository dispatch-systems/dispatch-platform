//! Dashboard queries with their row-to-API adapters.
use super::RoutesStore;
use crate::{
    api::types::{
        RouteAddress, RouteBreak, RouteDayView, RouteDays, RouteItinerary, RouteItineraryDetail,
        RoutePublication, RouteStop, RouteTask, RouteUnknownStop,
    },
    backend::{
        responses,
        rows::TaskRow,
        scope::{default_day, routes_today},
        shaping::{PreparedItinerary, Shaper, number, text},
    },
};
use dispatch_core::{
    Result,
    db::{Db, Store, s},
};
use dispatch_cortex::routes::{ItineraryCapture, Mode};
use serde_json::Value;
use std::collections::HashMap;

/// Every day with a publication at the DSP's station, newest first.
pub(super) fn route_days(store: &Store, id: &str) -> Result<RouteDays> {
    let today = routes_today(store, id)?;
    let station = store.profile(id)?.station_code;
    let db = store.routes_db(id)?;
    let days = db
        .all(
            &format!("{PUBLICATION_SELECT} WHERE station=? AND active=1 ORDER BY day DESC"),
            [&station],
        )?
        .iter()
        .map(publication)
        .collect();
    Ok(RouteDays {
        station,
        latest_day: default_day(Mode::Final, today),
        days,
    })
}

/// A day's publication with its driver summaries, or none.
pub(super) fn route_day(store: &Store, id: &str, day: &str) -> Result<Option<RouteDayView>> {
    dispatch_core::foundation::validate::date(day)?;
    let station = store.profile(id)?.station_code;
    let db = store.routes_db(id)?;
    let Some(row) = db.one(
        &format!("{PUBLICATION_SELECT} WHERE station=? AND day=? AND active=1"),
        [&station, day],
    )?
    else {
        return Ok(None);
    };
    let itineraries = db
        .all(
            &format!(
                "{ITINERARY_SELECT} WHERE i.publication_id=? ORDER BY i.route_code,i.driver_name"
            ),
            [s(&row, "id")],
        )?
        .iter()
        .map(itinerary_from)
        .collect();
    Ok(Some(RouteDayView {
        publication: publication(&row),
        itineraries,
    }))
}

/// One driver's itinerary for a day: its breaks and unknown stops as the day's rows hold them, and
/// its stops with their tasks and locations, and the tasks removed from it, as its response does, on
/// a day that has them.
pub(super) fn route_itinerary(
    store: &Store,
    id: &str,
    day: &str,
    itinerary_id: &str,
) -> Result<Option<RouteItineraryDetail>> {
    dispatch_core::foundation::validate::date(day)?;
    let station = store.profile(id)?.station_code;
    let db = store.routes_db(id)?;
    let Some(row) = db.one(
        &format!("{PUBLICATION_SELECT} WHERE station=? AND day=? AND active=1"),
        [&station, day],
    )?
    else {
        return Ok(None);
    };
    let publication_id = s(&row, "id").to_owned();
    let Some(itinerary) = db
        .one(
            &format!("{ITINERARY_SELECT} WHERE i.publication_id=? AND i.itinerary_id=?"),
            [&publication_id, itinerary_id],
        )?
        .as_ref()
        .map(itinerary_from)
    else {
        return Ok(None);
    };
    let read = stored(&db, &publication_id, &itinerary)?;
    let breaks = db
        .all(
            "SELECT * FROM breaks WHERE publication_id=? AND itinerary_id=? ORDER BY planned,ordinal",
            [&publication_id, itinerary_id],
        )?
        .iter()
        .map(|b| RouteBreak {
            planned: b["planned"] == 1,
            break_id: b["break_id"].as_str().map(str::to_owned),
            kind: b["kind"].as_str().map(str::to_owned),
            state: b["state"].as_str().map(str::to_owned),
            started_at: b["started_at"].as_i64(),
            ended_at: b["ended_at"].as_i64(),
            planned_start_at: b["planned_start_at"].as_i64(),
            planned_end_at: b["planned_end_at"].as_i64(),
        })
        .collect();
    let unknown_stops = db
        .all(
            "SELECT * FROM unknown_stops WHERE publication_id=? AND itinerary_id=? ORDER BY ordinal",
            [&publication_id, itinerary_id],
        )?
        .iter()
        .map(|u| RouteUnknownStop {
            entered_at: u["entered_at"].as_i64(),
            exited_at: u["exited_at"].as_i64(),
            enter_latitude: u["enter_latitude"].as_f64(),
            enter_longitude: u["enter_longitude"].as_f64(),
            exit_latitude: u["exit_latitude"].as_f64(),
            exit_longitude: u["exit_longitude"].as_f64(),
        })
        .collect();
    Ok(Some(RouteItineraryDetail {
        publication: publication(&row),
        itinerary,
        stops: read.as_ref().map(|read| stops_from(read, |stop, _| stop)),
        breaks,
        unknown_stops,
        inactive_tasks: read.as_ref().map(removed_from),
    }))
}

/// An itinerary of a publication shaped from its response, or none on a day without them. Its stops
/// and tasks take nothing from the day's lists, so those aren't read.
fn stored(
    db: &Db,
    publication: &str,
    itinerary: &RouteItinerary,
) -> Result<Option<PreparedItinerary>> {
    let name = responses::itinerary_name(&itinerary.itinerary_id);
    let Some(detail) = responses::read(db, publication, &name)? else {
        return Ok(None);
    };
    let captured = ItineraryCapture {
        id: itinerary.itinerary_id.clone(),
        transporter_id: itinerary.transporter_id.clone(),
        detail,
    };
    Shaper::new(&Value::Null).shape(&captured).map(Some)
}
/// `tasks` in the order they were executed, those without a time first.
fn in_order(tasks: &[TaskRow]) -> impl Iterator<Item = &TaskRow> {
    let mut tasks: Vec<_> = tasks.iter().collect();
    tasks.sort_by_key(|task| (task.executed_at, &task.id));
    tasks.into_iter()
}
/// What a live itinerary adds over historical route rows: the RMS route id for on-demand
/// task details, expected stop times, per-task street addresses for multi-location stops,
/// driver aid numbers, any container/tote label present before delivery, and dog risk.
pub struct LiveItinerary {
    pub rms_route_id: Option<String>,
    pub stops: Vec<LiveItineraryStop>,
}
pub struct LiveItineraryStop {
    pub stop: RouteStop,
    pub dispatch_stop: Option<bool>,
    pub expected_at: Option<i64>,
    pub tasks: Vec<LiveItineraryTask>,
}
pub struct LiveItineraryTask {
    pub task: RouteTask,
    pub address: Option<String>,
    pub planned_latitude: Option<f64>,
    pub planned_longitude: Option<f64>,
    pub tr_id: Option<String>,
    pub driver_aid: Option<String>,
    pub container: Option<String>,
    pub dog_risk: Option<String>,
}

/// Street line for one address, joining a secondary unit (`address2`) unless it is already
/// the full trailing unit designation on `address1`.
fn address_line(address: &Value) -> Option<String> {
    let line1 = text(&address["address1"]);
    let line2 = text(&address["address2"]);
    match (line1, line2) {
        (Some(a), Some(b)) => {
            let a_low = a.to_ascii_lowercase();
            let b_low = b.to_ascii_lowercase();
            let already_present = a_low == b_low
                || a_low
                    .strip_suffix(&b_low)
                    .is_some_and(|prefix| prefix.ends_with([' ', ',', '#']));
            if already_present {
                Some(a)
            } else {
                Some(format!("{a}, {b}"))
            }
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

/// A selected live itinerary, without storing it. Its expected times and live-only task
/// fields are useful only while it is being driven, so they stay out of the historical response.
pub fn live_stops(captured: &ItineraryCapture) -> Result<LiveItinerary> {
    let read = Shaper::new(&Value::Null).shape(captured)?;
    let rms_route_id = read
        .rows
        .columns
        .iter()
        .find_map(|(k, v)| (k == "route_id").then(|| text(v)).flatten());
    let addresses: HashMap<_, _> = (read.addresses.iter())
        .filter_map(|address| Some((text(&address["addressId"])?, address)))
        .collect();
    let mut by_stop: HashMap<&str, Vec<LiveItineraryTask>> = HashMap::new();
    for task in in_order(&read.tasks) {
        let addr_obj = task
            .address_id
            .as_deref()
            .and_then(|id| addresses.get(id).copied());
        let addr = addr_obj.and_then(address_line);
        let planned_latitude = addr_obj.and_then(|a| number(&a["geocode"]["latitude"]));
        let planned_longitude = addr_obj.and_then(|a| number(&a["geocode"]["longitude"]));
        by_stop
            .entry(&task.stop_id)
            .or_default()
            .push(LiveItineraryTask {
                task: task_from(task, true),
                address: addr,
                planned_latitude,
                planned_longitude,
                tr_id: task.tr_id.clone(),
                driver_aid: task.driver_aid.clone(),
                container: task.container.clone(),
                dog_risk: task.dog_risk.clone(),
            });
    }
    let mut stops: Vec<_> = read.stops.iter().collect();
    stops.sort_by_key(|stop| (stop.sequence, &stop.id));
    let stops = stops
        .into_iter()
        .map(|stop| {
            let live_tasks = by_stop.remove(stop.id.as_str()).unwrap_or_default();
            let tasks = live_tasks.iter().map(|t| t.task.clone()).collect();
            LiveItineraryStop {
                dispatch_stop: stop.dispatch_stop,
                stop: RouteStop {
                    stop_id: stop.id.clone(),
                    sequence: stop.sequence,
                    stop_type: stop.stop_type.clone(),
                    planned_start_at: stop.planned_start_at,
                    planned_end_at: stop.planned_end_at,
                    address: (stop.address_id.as_ref()).map(|id| {
                        address_from(id, addresses.get(id).copied().unwrap_or(&Value::Null))
                    }),
                    tasks,
                },
                expected_at: stop.expected_start_at,
                tasks: live_tasks,
            }
        })
        .collect();
    Ok(LiveItinerary {
        rms_route_id,
        stops,
    })
}

/// An itinerary's stops in their sequence, each with its active tasks and where it is.
fn stops_from<T>(read: &PreparedItinerary, make: impl Fn(RouteStop, Option<i64>) -> T) -> Vec<T> {
    let mut tasks: HashMap<&str, Vec<RouteTask>> = HashMap::new();
    for task in in_order(&read.tasks) {
        let of_stop = tasks.entry(&task.stop_id).or_default();
        of_stop.push(task_from(task, true));
    }
    let addresses: HashMap<_, _> = (read.addresses.iter())
        .filter_map(|address| Some((text(&address["addressId"])?, address)))
        .collect();
    let mut stops: Vec<_> = read.stops.iter().collect();
    stops.sort_by_key(|stop| (stop.sequence, &stop.id));
    (stops.into_iter())
        .map(|stop| {
            make(
                RouteStop {
                    stop_id: stop.id.clone(),
                    sequence: stop.sequence,
                    stop_type: stop.stop_type.clone(),
                    planned_start_at: stop.planned_start_at,
                    planned_end_at: stop.planned_end_at,
                    address: (stop.address_id.as_ref()).map(|id| {
                        address_from(id, addresses.get(id).copied().unwrap_or(&Value::Null))
                    }),
                    tasks: tasks.remove(stop.id.as_str()).unwrap_or_default(),
                },
                stop.expected_start_at,
            )
        })
        .collect()
}

/// The tasks removed from an itinerary's route.
fn removed_from(read: &PreparedItinerary) -> Vec<RouteTask> {
    let removed = in_order(&read.inactive);
    removed.map(|task| task_from(task, false)).collect()
}

/// The itinerary and day-summary columns a `RouteItinerary` is read from.
const ITINERARY_SELECT: &str = "SELECT i.itinerary_id,i.transporter_id,i.driver_name,\
    i.route_code,i.execution_status,i.progress_status,\
    d.departed_at,d.first_stop_at,d.last_stop_at,d.session_end_at,d.stops_total,d.stops_completed,d.tasks_total,\
    d.delivered,d.picked_up,d.not_delivered,d.breaks_secs,d.overtime_secs \
    FROM itineraries i JOIN driver_days d ON d.publication_id=i.publication_id AND d.itinerary_id=i.itinerary_id";
fn itinerary_from(r: &Value) -> RouteItinerary {
    RouteItinerary {
        itinerary_id: s(r, "itinerary_id").into(),
        transporter_id: s(r, "transporter_id").into(),
        driver_name: s(r, "driver_name").into(),
        route_code: r["route_code"].as_str().map(str::to_owned),
        execution_status: r["execution_status"].as_str().map(str::to_owned),
        progress_status: r["progress_status"].as_str().map(str::to_owned),
        departed_at: r["departed_at"].as_i64(),
        first_stop_at: r["first_stop_at"].as_i64(),
        last_stop_at: r["last_stop_at"].as_i64(),
        session_end_at: r["session_end_at"].as_i64(),
        stops_total: r["stops_total"].as_i64().unwrap_or(0),
        stops_completed: r["stops_completed"].as_i64().unwrap_or(0),
        tasks_total: r["tasks_total"].as_i64().unwrap_or(0),
        delivered: r["delivered"].as_i64().unwrap_or(0),
        picked_up: r["picked_up"].as_i64().unwrap_or(0),
        not_delivered: r["not_delivered"].as_i64().unwrap_or(0),
        breaks_secs: r["breaks_secs"].as_i64(),
        overtime_secs: r["overtime_secs"].as_i64(),
    }
}
fn task_from(task: &TaskRow, active: bool) -> RouteTask {
    RouteTask {
        task_id: task.id.clone(),
        tracking_id: task.tracking_id.clone(),
        order_id: task.order_id.clone(),
        task_type: task.task_type.clone(),
        task_state: task.task_state.clone(),
        state_context: task.state_context.clone(),
        execution_status: task.execution_status.clone(),
        executed_at: task.executed_at,
        window_start_at: task.window_start_at,
        window_end_at: task.window_end_at,
        latitude: task.latitude,
        longitude: task.longitude,
        address_id: task.address_id.clone(),
        address_type: task.address_type.clone(),
        active,
    }
}
/// The address `id` names, as its itinerary's response sends it: null when it sends none.
fn address_from(id: &str, address: &Value) -> RouteAddress {
    RouteAddress {
        address_id: id.to_owned(),
        address1: text(&address["address1"]),
        city: text(&address["city"]),
        state: text(&address["state"]),
        postal_code: text(&address["postalCode"]),
        latitude: number(&address["geocode"]["latitude"]),
        longitude: number(&address["geocode"]["longitude"]),
    }
}

/// The columns a `RoutePublication` is read from.
pub(super) const PUBLICATION_SELECT: &str = "SELECT id,day,mode,station,collected_at,\
    route_count,itinerary_count,stop_count,task_count FROM route_publications";
pub(super) fn publication(row: &Value) -> RoutePublication {
    RoutePublication {
        id: s(row, "id").into(),
        day: s(row, "day").into(),
        mode: s(row, "mode").into(),
        station: s(row, "station").into(),
        collected_at: s(row, "collected_at").into(),
        route_count: row["route_count"].as_i64().unwrap_or(0),
        itinerary_count: row["itinerary_count"].as_i64().unwrap_or(0),
        stop_count: row["stop_count"].as_i64().unwrap_or(0),
        task_count: row["task_count"].as_i64().unwrap_or(0),
    }
}
