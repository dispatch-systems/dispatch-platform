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

#[test]
fn shared_buildings_drop_units_and_spaces_require_explicit_identifiers() {
    let row = |kind: &str, line: &str, second: &str| {
        let a = json!({"address1":line,"address2":second,"city":"Example","state":"CA","postalCode":"90000","name":"Private","instructions":"Gate 3200"});
        let t = json!({"addressTypeInfo":format!("STREET_DELIVERY,{kind}")});
        serde_json::to_value(address(-121.0, 38.0, &a, &t)).unwrap()
    };
    for (kind, line, secondary) in [
        ("RESIDENTIAL", "123 Example Road Apt 42", ""),
        ("APARTMENT", "123 Example Road", "Unit 99"),
        (
            "RESIDENTIAL,MULTI_FAMILY",
            "123 Example Road",
            "Apartment #34",
        ),
        ("BUSINESS", "123 Example Road", ""),
        ("COMMERCIAL", "123 Example Road STE. 8A", ""),
        ("COMMERCIAL", "123 Example Road", "Suite Z"),
    ] {
        assert_eq!(
            row(kind, line, secondary),
            json!([
                -121.0,
                38.0,
                "123 Example Road",
                "Example",
                "CA",
                "90000",
                "building"
            ])
        );
    }
    for (line, secondary) in [
        ("123 Example Road SPC #12a", ""),
        ("123 Example Road", "Space 12A"),
    ] {
        assert_eq!(
            row("RESIDENTIAL", line, secondary),
            json!([
                -121.0,
                38.0,
                "123 Example Road",
                "Example",
                "CA",
                "90000",
                "SPC 12A"
            ])
        );
    }
    for (kind, line, secondary) in [
        ("RESIDENTIAL", "123 Example Road Apt 32", "SPC 7"),
        ("RESIDENTIAL", "123 Example Road", "SPC #2 Gate 4444"),
        ("RESIDENTIAL", "123 Example Road", "Lot 4"),
        ("RESIDENTIAL", "123 Example Road", "SPC 4.2"),
        ("RESIDENTIAL", "123 Example Road", "SPC 5551212"),
        ("RESIDENTIAL", "123 Example Road", "SPC A"),
        ("BUSINESS", "123 Example Road", "SPC 7"),
        ("COMMERCIAL", "123 Example Road C/O John", ""),
        ("COMMERCIAL", "123 Example Road", "Suite name"),
        ("COMMERCIAL", "123 Example Road Gate 4477", ""),
        ("COMMERCIAL", "123 Example Road 2", ""),
        ("COMMERCIAL", "123 Example Road Private Name Lane", ""),
        ("COMMERCIAL,RESIDENTIAL", "123 Example Road", ""),
        ("UNKNOWN", "123 Example Road", ""),
    ] {
        assert_eq!(row(kind, line, secondary), Value::Null);
    }
}
