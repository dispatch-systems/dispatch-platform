use super::*;
use crate::backend::{
    rows::{StopFields, TaskFields},
    tests::request,
};
use dispatch_cortex::routes::{Mode, fixture};

/// A stop as a JSON tree holds it, read as shaping read every itinerary before `wire`: what
/// the typed reading answers as.
impl StopFields for Value {
    type Task = Value;
    fn field(&self, key: &str) -> &Value {
        &self[key]
    }
    fn tasks(&self) -> impl Iterator<Item = &Value> {
        self["tasks"].as_array().into_iter().flatten()
    }
}
/// A task as a JSON tree holds it.
impl TaskFields for Value {
    fn field(&self, key: &str) -> &Value {
        &self[key]
    }
    fn inner(&self, object: &str, key: &str) -> &Value {
        &self[object][key]
    }
    fn events(&self) -> Value {
        Value::Array(
            self["recentTaskEvents"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|e| json!([e["executionTime"], e["taskState"], e["taskStateContext"]]))
                .collect(),
        )
    }
}
#[test]
fn an_itinerary_read_straight_from_its_response_shapes_as_from_its_tree() {
    let capture = fixture(&request(Mode::Snapshot)).unwrap();
    let shaper = Shaper::new(&capture.lists.summaries);
    // Fields missing, repeated, of another kind than expected, or not objects at all, as text:
    // a tree built here would keep one of each repeated field before either reading saw it.
    let odd = r#"{"itineraryDetails":{"itineraryId":"it-9","transporterId":"driver-1","routeCode":"CX9",
        "stopProgress":{"completed":"1"},"plannedBreaks":[{"breakId":"b1","plannedStart":1758800000}],
        "stops":[null, 5, {"stopId":"s0","stopId":"s1","sequenceNumber":"3","dispatchStopFlag":true,
            "itineraryStopType":["DROP_OFF"],"addressId":{"id":"a1"},"plannedStartTime":"soon",
            "tasks":[{"taskId":"t1","transporterId":"driver-1","domainMap":"none","weight":"1.5","length":2,
                "taskType":"DROP_OFF","taskState":"DELIVERED","actualExecutionTime":1758800000.5,
                "recentTaskEvents":[{"executionTime":{"at":1},"taskState":"X"},7]},
                {"taskId":"t1","taskType":"PICK_UP"},{"taskId":["t5"]},{"taskId":"t2","transporterId":"driver-2"},
                {"taskId":"t3","taskId":"t4","executionGeocode":{"latitude":"47.1","longitude":[1]},
                "highValueTaskFlag":true,"timeWindowed":"true","recentTaskEvents":{"at":1}}]},
            {"sequenceNumber":4,"tasks":"none"}],
        "inactiveTasks":[{"taskId":"t9"},{"taskId":"t9","taskState":"X"},"t8",{"taskId":"t4"}]},
        "addresses":[{"addressId":"a1","geocode":{"latitude":1}}],"transporters":"none"}"#;
    let odd = ItineraryCapture {
        id: "it-9".into(),
        transporter_id: "driver-1".into(),
        detail: dispatch_cortex::routes::Detail::of_text(odd).unwrap(),
    };
    for captured in capture.itineraries.iter().chain([&odd]) {
        let typed = shaper.shape(captured).unwrap();
        let tree: Value = serde_json::from_str(&captured.detail.text().unwrap()).unwrap();
        let detail = &tree["itineraryDetails"];
        let (stops, tasks, day) = stop_rows(
            detail["stops"].as_array().into_iter().flatten(),
            &detail["stopProgress"],
            &captured.transporter_id,
        );
        let removed = detail["inactiveTasks"].as_array().into_iter().flatten();
        let inactive = inactive_rows(removed, &tasks);
        let day = DayRow {
            removed: inactive.len() as i64,
            ..day
        };
        let (id, driver) = (&captured.id, &captured.transporter_id);
        let from_tree = PreparedItinerary {
            rows: shaper.rows(id, driver, detail, &tree["transporters"], day),
            stops,
            tasks,
            inactive,
            unknown_stops: unknown_stop_rows(detail),
            addresses: tree["addresses"].as_array().cloned().unwrap_or_default(),
            raw_bytes: captured.detail.bytes(),
            raw: typed.raw.clone(),
        };
        assert!(!from_tree.tasks.is_empty() && !from_tree.stops.is_empty());
        assert_eq!(
            serde_json::to_string(&typed).unwrap(),
            serde_json::to_string(&from_tree).unwrap()
        );
    }
    // Of a field repeated, the last is read; of a task both on the route and removed from it, the
    // one on the route.
    let read = shaper.shape(&odd).unwrap();
    assert!(read.stops.iter().any(|stop| stop.id == "s1"));
    assert!(read.tasks.iter().any(|task| task.id == "t4"));
    let removed: Vec<_> = read.inactive.iter().map(|task| task.id.as_str()).collect();
    assert_eq!((removed, read.rows.day.removed), (vec!["t9"], 1));
    // A detail that isn't an object is no itinerary.
    let refused = shaper.shape(&ItineraryCapture {
        detail: dispatch_cortex::routes::Detail::of_text(
            &json!({"itineraryDetails":[]}).to_string(),
        )
        .unwrap(),
        ..odd
    });
    assert_eq!(refused.unwrap_err().code, "routes_capture_invalid");
}

#[test]
fn an_itinerary_read_by_its_days_list_alone_has_the_rows_its_response_gives_it() {
    let capture = fixture(&request(Mode::Snapshot)).unwrap();
    let shaper = Shaper::new(&capture.lists.summaries);
    for captured in &capture.itineraries {
        let listed = shaper.listed(&captured.id, &captured.transporter_id);
        let mut whole = shaper.shape(captured).unwrap().rows;
        // Only its response says whom it rescued, when it first delivered, what it picked up and
        // what was taken off its route.
        // The list's last stop is one that delivered nothing too, and its tasks are its packages,
        // each a pick-up and a delivery in the response.
        let rescues = whole
            .columns
            .iter_mut()
            .find(|(c, _)| c == "rescue_actions");
        let rescues = std::mem::take(&mut rescues.unwrap().1);
        let day = &mut whole.day;
        assert!(!rescues.is_null() && day.first_stop_at.is_some());
        assert_eq!((day.picked_up, day.removed), (2, 1));
        assert!(day.last_stop_at <= listed.day.last_stop_at);
        *day = DayRow {
            first_stop_at: None,
            last_stop_at: listed.day.last_stop_at,
            tasks_total: day.tasks_total - day.picked_up,
            picked_up: 0,
            removed: 0,
            ..day.clone()
        };
        assert_eq!(
            serde_json::to_string(&listed).unwrap(),
            serde_json::to_string(&whole).unwrap()
        );
    }

    // More delivered than it lists leaves none undelivered. Before it departs, its start stands in,
    // and a list saying nothing of its stops counts none.
    let mut summaries = capture.lists.summaries.clone();
    let summary = summaries["itinerarySummaries"][0].as_object_mut().unwrap();
    summary.insert("totalPackages".into(), json!(1));
    summary.remove("transporterTimeAttributes");
    summary.remove("stopProgress");
    let started = stamp(&summary["itineraryStartTime"]);
    let day = Shaper::new(&summaries)
        .listed("itinerary-1", "driver-1")
        .day;
    assert_eq!((day.delivered, day.not_delivered), (2, 0));
    assert_eq!((day.stops_total, day.stops_completed), (0, 0));
    assert!(started.is_some() && day.departed_at == started);
}
