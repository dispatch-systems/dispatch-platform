use super::*;
use dispatch_cortex::routes::Compressed;
use serde_json::json;

#[test]
fn live_packets_are_scoped_minimal_and_replace_corrected_observations() {
    let dir = tempfile::tempdir().unwrap();
    let mut batch = Batch {
        folder: dir.path().to_owned(),
        day: "2025-01-02".into(),
        capture: ItineraryCapture {
            id: "route".into(),
            transporter_id: "driver".into(),
            detail: Compressed::of_text("{}").unwrap(),
        },
    };
    batch.store().unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    fs::write(dir.path().join("enabled"), "").unwrap();
    let mut task = json!({"taskId":"a","addressId":"home","taskState":"DELIVERED","taskType":"DROP_OFF","executionStatus":"COMPLETE","addressTypeInfo":"RESIDENTIAL,STREET_DELIVERY","trackingId":"private","latitude":10});
    let mut data = json!({"addresses":[{"addressId":"home","geocode":{"longitude":-121,"latitude":38},
        "address1":"123 Example Road","city":"Example","state":"CA","postalCode":"90000",
        "name":"private","instructions":"private"}],
        "itineraryDetails":{"stops":[{"latitude":4,"tasks":[task]}]}});
    let file = dir
        .path()
        .join(&batch.day)
        .join(format!("{}.json", crypto::sha("route")));
    let mut write = |data: &Value| {
        batch.capture.detail = Compressed::of_text(&data.to_string()).unwrap();
        batch.store().unwrap();
        serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap()
    };
    assert_eq!(
        write(&data),
        json!([[-121.0, 38.0, "123 Example Road", "Example", "CA", "90000"]])
    );
    data["addresses"][0]["address2"] = json!("unit 2");
    assert_eq!(write(&data), json!([[-121.0, 38.0, "", "", "", ""]]));
    let mut foreign = task.clone();
    foreign["transporterId"] = json!("other");
    data["itineraryDetails"]["stops"] = json!([{"tasks":null},{},{"tasks":[foreign]}]);
    assert_eq!(write(&data), json!([]));
    let mut corrected = task.clone();
    corrected["taskState"] = json!("FAILED");
    data["itineraryDetails"]["stops"] = json!([{"sequenceNumber":"1","tasks":[corrected,task]},
        {"sequenceNumber":1,"tasks":[{"taskId":"b","taskType":"DROP_OFF","taskState":"DELIVERED","executionStatus":"COMPLETE","addressId":"home"}]}]);
    assert_eq!(write(&data), json!([]));
    task["taskState"] = json!("FAILED");
    data["itineraryDetails"]["stops"][0]["tasks"] = json!([task]);
    assert_eq!(write(&data), json!([]));
}
