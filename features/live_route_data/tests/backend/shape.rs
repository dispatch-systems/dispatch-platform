use super::*;
use dispatch_cortex::routes::Compressed;
use serde_json::json;

#[test]
fn a_marked_package_remains_visible_with_its_delivery_and_not_the_station_return() {
    let capture = ItineraryCapture {
        id: "route".into(),
        transporter_id: "driver".into(),
        detail: Compressed::of_text(
            &json!({"itineraryDetails":{"stationAddressId":"depot","stops":[
                {"stopId":"door","sequenceNumber":1,"addressId":"home","tasks":[
                    {"taskId":"a","taskType":"DROP_OFF","taskState":"REATTEMPTABLE"},
                    {"taskId":"b","taskType":"DROP_OFF","taskState":"NOT_DELIVERED","taskStateContext":"OBJECT_MISSING"},
                    {"taskId":"c","taskType":"DROP_OFF","scannableId":"box","taskState":"BACK_TO_ORIGIN","taskStateContext":"DAMAGED"},
                    {"taskId":"d","taskType":"DROP_OFF","executionStatus":"ATTEMPTED","taskStateContext":"CUSTOMER_UNAVAILABLE"},
                    {"taskId":"e","taskType":"DROP_OFF","taskState":"DELIVERED","taskStateContext":"OBJECT_MISSING"},
                    {"taskId":"f","taskType":"DROP_OFF","taskState":"PICKED_UP"}
                ]},
                {"stopId":"station","sequenceNumber":2,"addressId":"depot","tasks":[
                    {"taskId":"r","taskType":"RETURN","scannableId":"box","taskState":"BACK_TO_ORIGIN","executionStatus":"COMPLETE"}
                ]}
            ]}}).to_string()
        ).unwrap(),
    };
    let stops = detail(capture, 1, &ShiftCache::default())
        .unwrap()
        .detail
        .stops;
    let marked: Vec<_> = stops
        .iter()
        .flat_map(|s| &s.packages)
        .filter(|p| p.status == "issue")
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(marked, ["a", "b", "c", "d"]);
    use LiveIssueKind::*;
    assert_eq!(
        stops
            .iter()
            .flat_map(|s| &s.packages)
            .filter_map(|p| p.exception)
            .collect::<Vec<_>>(),
        [Reattemptable, Missing, Returned, Other]
    );
}

#[test]
fn only_the_opening_dispatch_is_removed_and_its_bags_reach_the_customer_stops() {
    let pickup = json!({"stopId":"origin","sequenceNumber":1, "tasks":[
        {"taskId":"p1","taskType":"PICK_UP","scannableId":"a","containerName":"3318_GRN"},
        {"taskId":"p2","taskType":"PICK_UP","scannableId":"b","taskState":"MISSING"}
    ]});
    let delivery = json!({"stopId":"d","sequenceNumber":2,"tasks":[
        {"taskId":"d1","taskType":"DROP_OFF","scannableId":"a","taskState":"PICKED_UP"},
        {"taskId":"d2","taskType":"DROP_OFF","scannableId":"b"}
    ]});
    let later = json!({"stopId":"return","sequenceNumber":3,"tasks":[
        {"taskId":"r","taskType":"PICK_UP","scannableId":"c"}
    ]});
    let project = |start: Value| {
        let capture = ItineraryCapture {
            id: "route".into(),
            transporter_id: "driver".into(),
            detail: Compressed::of_text(
                &json!({"itineraryDetails":{"stops":[start, delivery, later]}}).to_string(),
            )
            .unwrap(),
        };
        detail(capture, 1, &ShiftCache::default())
            .unwrap()
            .detail
            .stops
    };
    let stops = project(pickup.clone());
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.id.as_str(), s.number))
            .collect::<Vec<_>>(),
        [("d", 1), ("return", 2)]
    );
    assert_eq!(stops[0].packages[0].tote.as_deref(), Some("3318_GRN"));

    let mut customer = pickup.clone();
    customer["tasks"][1]["scannableId"] = json!("unrelated");
    assert_eq!(project(customer.clone())[0].id, "origin");
    customer["dispatchStopFlag"] = json!(true);
    assert_eq!(project(customer.clone())[0].id, "d");
    customer["tasks"][0]["taskType"] = json!("DROP_OFF");
    assert_eq!(project(customer)[0].id, "origin");
}

#[test]
fn station_id_distinguishes_a_loadout_from_customer_issues_even_when_dispatch_is_false() {
    let project = |start: Value| {
        let capture = ItineraryCapture {
            id: "route".into(),
            transporter_id: "driver".into(),
            detail: Compressed::of_text(
                &json!({"itineraryDetails":{"stationAddressId":"depot","stops":[
                    start,
                    {"stopId":"door","sequenceNumber":2,"addressId":"home","tasks":[
                        {"taskId":"d","taskType":"DROP_OFF","scannableId":"a","taskState":"MISSING"}
                    ]},
                    {"stopId":"return","sequenceNumber":3,"addressId":"shop","tasks":[
                        {"taskId":"r","taskType":"PICK_UP","taskState":"PICKUP_FAILED"}
                    ]}
                ]}})
                .to_string(),
            )
            .unwrap(),
        };
        detail(capture, 1, &ShiftCache::default())
            .unwrap()
            .detail
            .stops
    };
    let mut start = json!({"stopId":"origin","sequenceNumber":1,"addressId":"depot",
    "dispatchStopFlag":false,"itineraryStopType":"PICK_UP","tasks":[
        {"taskId":"p","taskType":"PICK_UP","scannableId":"a","taskState":"MISSING"}
    ]});
    assert_eq!(project(start.clone())[0].id, "door");
    start["tasks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"taskId":"placeholder","taskType":"UNKNOWN"}));
    let stops = project(start.clone());
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.id.as_str(), s.number, s.packages[0].status))
            .collect::<Vec<_>>(),
        [("door", 1, "issue"), ("return", 2, "issue")]
    );
    start["tasks"][1]["taskType"] = json!("DROP_OFF");
    assert_eq!(project(start.clone())[0].id, "origin");
    start["tasks"].as_array_mut().unwrap().pop();
    for field in ["customerReturn", "customerReturnTaskFlag"] {
        let mut failed = start.clone();
        failed["tasks"][0][field] = json!(true);
        failed["tasks"][0]["taskState"] = json!("PICKUP_FAILED");
        let stops = project(failed);
        assert_eq!(stops[0].id, "origin", "{field}");
        assert_eq!(stops[0].packages[0].status, "issue");
    }
    start["customerReturnStopFlag"] = json!(true);
    assert_eq!(project(start.clone())[0].id, "origin");
    start["customerReturnStopFlag"] = json!(false);
    start["addressId"] = json!("shop");
    assert_eq!(project(start)[0].id, "origin");
}
