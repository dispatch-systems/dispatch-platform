use crate::collections::routes::{
    page::patterns,
    protocol::{CaptureBudget, ITINERARY, owned_by},
};
use crate::routes::{Capture, Collection, Detail, Mode, Request, fixture};
use serde_json::json;
use std::sync::Arc;

#[test]
fn a_job_carries_a_capture_compressed_and_it_reads_as_it_was() {
    let request = Request {
        collection: Collection::Routes,
        mode: Mode::Final,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: None,
        provider: None,
    };
    let capture = fixture(&request).unwrap();
    let texts = |capture: &Capture| -> Vec<String> {
        let text = |itinerary: &crate::routes::ItineraryCapture| itinerary.detail.text().unwrap();
        capture.itineraries.iter().map(text).collect()
    };
    let held = texts(&capture);
    assert!(!held.is_empty());
    let written = serde_json::to_value(&capture).unwrap();
    let mut carried = capture.carried().unwrap();
    // Each response goes compressed as it was held, never as its text.
    let details = |capture: &serde_json::Value| -> Vec<serde_json::Value> {
        let itineraries = capture["itineraries"].as_array().unwrap();
        itineraries
            .iter()
            .map(|itinerary| itinerary["detail"].clone())
            .collect()
    };
    for (detail, text) in details(&carried).iter().zip(&held) {
        let gzip = Detail::of_text(text).unwrap().gzip().len();
        assert_eq!(detail["bytes"], json!(text.len()));
        assert_eq!(detail["gzip"].as_str().unwrap().len(), gzip.div_ceil(3) * 4);
    }
    // It reads as the capture it was, as a capture written as text still does.
    let read: Capture = serde_json::from_value(carried.clone()).unwrap();
    assert_eq!(texts(&read), held);
    let read: Capture = serde_json::from_value(written.clone()).unwrap();
    assert_eq!(texts(&read), held);
    // And everything but the responses goes as it is written.
    for (itinerary, detail) in carried["itineraries"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .zip(details(&written))
    {
        itinerary["detail"] = detail;
    }
    assert_eq!(carried, written);
}

#[test]
fn concurrent_lanes_cannot_overbook_the_capture_budget() {
    let budget = Arc::new(CaptureBudget::new(crate::routes::MAX_CAPTURE_BYTES - 1).unwrap());
    let results = std::thread::scope(|scope| {
        let first = scope.spawn({
            let budget = budget.clone();
            move || budget.add(1)
        });
        let second = scope.spawn({
            let budget = budget.clone();
            move || budget.add(1)
        });
        [first.join().unwrap(), second.join().unwrap()]
    });
    assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
    assert!(results.iter().any(|result| result.is_err()));
}
#[test]
fn an_itinerary_is_owned_by_its_driver_without_reading_the_rest() {
    let text = r#"{"itineraryDetails":{"stops":[{"tasks":[]}],"itineraryId":"a","transporterId":"t"},"addresses":[]}"#;
    assert!(owned_by(text, "a", "t"));
    assert!(!owned_by(text, "a", "other"));
    assert!(!owned_by(text, "b", "t"));
    assert!(!owned_by("{}", "a", "t"));
}
#[test]
fn a_tab_pauses_only_its_data_responses() {
    let value = patterns(&[ITINERARY], "Response");
    let pattern = |kind: &str| {
        json!({"urlPattern": format!("*{ITINERARY}*"), "resourceType": kind,
            "requestStage": "Response"})
    };
    assert_eq!(value["patterns"], json!([pattern("XHR"), pattern("Fetch")]));
}
