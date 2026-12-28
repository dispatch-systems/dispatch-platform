use super::*;
use dispatch_cortex::routes::Compressed;
use serde_json::json;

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
