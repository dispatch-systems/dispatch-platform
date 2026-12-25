use crate::collections::routes::{
    page::patterns,
    protocol::{CaptureBudget, ITINERARY, owned_by},
};
use crate::routes::{Capture, Collection, Detail, Mode, Request, fixture};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, GzBuilder};
use serde_json::json;
use std::{io::Write, sync::Arc};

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
    let mut capture = fixture(&request).unwrap();
    // One response compressed as nothing here would compress it again.
    let first = &mut capture.itineraries[0].detail;
    let text = first.text().unwrap();
    let mut encoder = GzBuilder::new()
        .mtime(1)
        .write(Vec::new(), Compression::fast());
    encoder.write_all(text.as_bytes()).unwrap();
    *first = Detail::of_gzip(encoder.finish().unwrap(), text.len());
    let texts = |capture: &Capture| -> Vec<String> {
        let text = |itinerary: &crate::routes::ItineraryCapture| itinerary.detail.text().unwrap();
        capture.itineraries.iter().map(text).collect()
    };
    let held = texts(&capture);
    let gzips = |capture: &Capture| -> Vec<Vec<u8>> {
        let gzip = |itinerary: &crate::routes::ItineraryCapture| itinerary.detail.gzip().to_vec();
        capture.itineraries.iter().map(gzip).collect()
    };
    let compressed = gzips(&capture);
    let written = serde_json::to_value(&capture).unwrap();
    let mut carried = capture.carried().unwrap();
    let details = |capture: &serde_json::Value| -> Vec<serde_json::Value> {
        let itineraries = capture["itineraries"].as_array().unwrap();
        itineraries
            .iter()
            .map(|itinerary| itinerary["detail"].clone())
            .collect()
    };
    // Each response goes as the bytes it was held as, and is written as its text.
    for ((detail, text), gzip) in details(&carried).iter().zip(&held).zip(&compressed) {
        assert_eq!(detail["bytes"], json!(text.len()));
        assert_eq!(
            &STANDARD.decode(detail["gzip"].as_str().unwrap()).unwrap(),
            gzip
        );
    }
    assert_eq!(
        details(&written),
        held.iter().map(|text| json!(text)).collect::<Vec<_>>()
    );
    // It reads as the capture it was, as a capture written as text still does.
    let read: Capture = serde_json::from_value(carried.clone()).unwrap();
    assert_eq!(gzips(&read), compressed);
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
    let budget = Arc::new(CaptureBudget::default());
    budget.add(crate::routes::MAX_CAPTURE_BYTES - 1).unwrap();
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
