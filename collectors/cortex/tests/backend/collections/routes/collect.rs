use crate::collections::routes::{
    page::patterns,
    protocol::{CaptureBudget, ITINERARY, owned_by},
};
use crate::routes::{
    Capture, Collection, Compressed, Encoding, MAX_BODY, MAX_CAPTURE_BYTES, MAX_ITINERARIES, Mode,
    Request, capture::add_capture_bytes, fixture,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use flate2::{Compression, write::GzEncoder};
use serde_json::json;
use std::{io::Write, sync::Arc};

/// `text` as Amazon sends it.
fn sent(text: &str) -> Compressed {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(text.as_bytes()).unwrap();
    Compressed {
        encoding: Encoding::Gzip,
        body: encoder.finish().unwrap(),
        bytes: text.len(),
    }
}

#[test]
fn a_response_reads_as_its_text_however_it_is_compressed_and_only_whole() {
    let stops: Vec<_> = (1..=120)
        .map(|i| json!({"stopId":format!("stop-{i}"),"tasks":[{"taskId":format!("task-{i}")}]}))
        .collect();
    let text = &*json!({"itineraryDetails":{"stops":stops}}).to_string();
    let previous = Compressed {
        encoding: Encoding::Zstd,
        body: zstd::bulk::compress(text.as_bytes(), 9).unwrap(),
        bytes: text.len(),
    };
    for held in [Compressed::of_text(text).unwrap(), previous, sent(text)] {
        assert_eq!(held.text().unwrap(), text);
        let packed = held.clone().packed().unwrap();
        assert_eq!(
            (packed.encoding, &*packed.text().unwrap()),
            (Encoding::Zstd, text)
        );
        // One that isn't as long as it says isn't the response that was stored, and one longer
        // than a response may be isn't read at all.
        for (bytes, refused) in [
            (text.len() - 1, "routes_capture_invalid"),
            (text.len() + 1, "routes_capture_invalid"),
            (MAX_BODY + 1, "routes_source_too_large"),
        ] {
            let wrong = Compressed {
                bytes,
                ..held.clone()
            };
            assert_eq!(wrong.text().unwrap_err().code, refused);
        }
        let spoiled = Compressed {
            body: vec![0],
            ..held
        };
        assert_eq!(spoiled.text().unwrap_err().code, "operation_failed");
    }
}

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
    // One response as Amazon sent it, beside one packed here.
    let first = &mut capture.itineraries[0].detail;
    *first = sent(&first.text().unwrap());
    let texts = |capture: &Capture| -> Vec<String> {
        let text = |itinerary: &crate::routes::ItineraryCapture| itinerary.detail.text().unwrap();
        capture.itineraries.iter().map(text).collect()
    };
    let held = texts(&capture);
    let packed = |capture: &Capture| -> Vec<(Encoding, Vec<u8>)> {
        let packed = |itinerary: &crate::routes::ItineraryCapture| {
            (itinerary.detail.encoding, itinerary.detail.body.clone())
        };
        capture.itineraries.iter().map(packed).collect()
    };
    let compressed = packed(&capture);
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
    for ((detail, text), (encoding, body)) in details(&carried).iter().zip(&held).zip(&compressed) {
        let expected = json!({"encoding":encoding,"body":STANDARD.encode(body),"bytes":text.len()});
        assert_eq!(*detail, expected);
    }
    assert_eq!(
        details(&written),
        held.iter().map(|text| json!(text)).collect::<Vec<_>>()
    );
    // It reads as the capture it was, as a capture written as text still does.
    let read: Capture = serde_json::from_value(carried.clone()).unwrap();
    assert_eq!(packed(&read), compressed);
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
fn native_and_staged_itineraries_agree_on_embedded_scope_values() {
    use crate::routes::outline::Outline;
    for field in ["companyId", "serviceAreaId", "localDate"] {
        for raw in [
            "0",
            "[0, 1]",
            r#"" text ""#,
            " 0",
            "0 ",
            "\t0",
            "0\r",
            "\n0",
            "0\n",
        ] {
            let text = json!({"itineraryDetails":{
                "itineraryId":"route", "transporterId":"driver", "stops":[],
                (field):{"$serde_json::private::RawValue":raw}
            }})
            .to_string();
            assert_eq!(
                Outline::for_archive(&text, "route", "driver"),
                Outline::check(&text, "route", "driver", None).is_ok(),
                "{field} with {raw:?}"
            );
        }
    }
}

#[test]
fn native_itineraries_accept_the_limits_and_count_tasks_across_stops() {
    use crate::routes::{
        capture::{MAX_STOPS, MAX_TASKS},
        outline::Outline,
    };
    let accepted = |stops: &[serde_json::Value]| {
        let text = json!({"itineraryDetails":{
            "itineraryId":"route", "transporterId":"driver", "stops":stops
        }})
        .to_string();
        Outline::for_archive(&text, "route", "driver")
    };
    let mut stops = vec![json!({}); MAX_STOPS];
    stops[0] = json!({"tasks":vec![0; MAX_TASKS - 1]});
    stops[1] = json!({"tasks":[1]});
    assert!(accepted(&stops));
    stops.push(json!({}));
    assert!(!accepted(&stops));
    stops.truncate(2);
    stops[1] = json!({"tasks":[1, 2]});
    assert!(!accepted(&stops));
}

#[test]
fn aggregate_response_bytes_stop_at_the_daily_limit() {
    let chunk = MAX_CAPTURE_BYTES / MAX_ITINERARIES;
    let mut total = 0;
    for _ in 0..MAX_ITINERARIES {
        total = add_capture_bytes(total, chunk).unwrap();
    }
    total = add_capture_bytes(total, MAX_CAPTURE_BYTES - total).unwrap();
    assert_eq!(total, MAX_CAPTURE_BYTES);
    let error = add_capture_bytes(total, 1).unwrap_err();
    assert_eq!(error.code, "routes_source_too_large");
}
#[test]
fn concurrent_lanes_cannot_overbook_the_capture_budget() {
    let budget = Arc::new(CaptureBudget::default());
    budget.add(MAX_CAPTURE_BYTES - 1).unwrap();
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
