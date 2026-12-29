//! Routes storage: publication, supersession, the days a schedule queues and what the
//! views read.
use dispatch_core::State;
use dispatch_core::collection::browser::Collected;
use dispatch_core::db::{Db, Store, s};
use dispatch_core::foundation::config::Environment;
use dispatch_core::manifest::{Section, registry};
use dispatch_core::server::startup;
use dispatch_core::settings::{self, Saved};
use dispatch_core::testing as common;
use dispatch_cortex::{
    self as cortex,
    routes::{self, Capture, Compressed, Encoding, Mode, Request},
};
use dispatch_routes::{RouteItineraryDetail, RoutesStore};
use flate2::{Compression, write::GzEncoder};
use jiff::ToSpan;
use serde_json::{Value, json};
use std::{io::Write, sync::Arc};

/// Routes, and the Cortex collector whose routes it keeps.
fn install() {
    common::install(&[&cortex::COLLECTOR], &[&dispatch_routes::FEATURE]);
}

fn request(day: &str, mode: Mode) -> Request {
    Request::parse(
        &json!({"collection":"routes","mode":mode.as_str(),"date":day,"station":"TST1",
        "timezone":"UTC","dspName":"Test Owner","dspAbbreviation":"NLOG"}),
    )
    .unwrap()
    .unwrap()
}
/// A DSP with a station and an enabled Cortex connection.
fn ready() -> (tempfile::TempDir, Store, String) {
    let (root, db, id) = common::bootstrapped();
    station(&db, &id);
    (root, db, id)
}
/// Gives the DSP a station and an enabled Cortex connection.
fn station(db: &Store, id: &str) {
    db.set_profile(
        id,
        json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
    )
    .unwrap();
    common::ready_connection(db, id, cortex::PROVIDER).unwrap();
}
/// Leases `job`, the DSP's next, to a worker and stages `capture` for it by Routes' keeper, as the
/// executor does. Answers what the keeper staged: the day's inactive publication.
async fn stage(
    state: &Arc<State>,
    db: &Store,
    id: &str,
    job: &str,
    capture: Capture,
) -> dispatch_core::Result<Collected> {
    let leased = db.claim_job("worker", |dsp, _| dsp == id).unwrap();
    assert_eq!(leased.map(|leased| leased.id).as_deref(), Some(job));
    let collected = Collected {
        data: capture.carried().unwrap(),
        scope: None,
    };
    let keeper = registry().keeper(routes::JOB_KIND);
    keeper.stage(state, id, job, "worker", collected).await
}
/// Publishes what `stage` staged for `job` by Routes' keeper, as the executor does.
fn publish_staged(db: &Store, id: &str, job: &str, staged: Collected) -> dispatch_core::Result<()> {
    registry()
        .keeper(routes::JOB_KIND)
        .publish(db, id, job, staged)
}
/// Queues `day`, stages `capture` for that job and publishes it, as the executor does.
async fn publish(
    state: &Arc<State>,
    db: &Store,
    id: &str,
    key: &str,
    day: &str,
    capture: &Capture,
) -> String {
    let jobs = db
        .enqueue_routes(id, None, key, Some(day), capture.mode, 1)
        .unwrap();
    let job = s(&jobs[0], "id").to_owned();
    finish(state, db, id, &job, capture).await;
    job
}
/// Stages `capture` for `job` and publishes it, as the executor does.
async fn finish(state: &Arc<State>, db: &Store, id: &str, job: &str, capture: &Capture) {
    let staged = stage(state, db, id, job, capture.clone()).await.unwrap();
    publish_staged(db, id, job, staged).unwrap();
    // The executor publishes in the same transaction that finishes the job.
    common::set_job_status(db, job, "succeeded").unwrap();
}
/// Runs the sweep until nothing is left for it.
fn sweep(db: &Store, id: &str) -> usize {
    let mut steps = 0;
    while db.sweep_routes(id).unwrap() {
        steps += 1;
    }
    steps
}
fn count(db: &Store, id: &str, sql: &str) -> i64 {
    db.routes_db(id).unwrap().count(sql, []).unwrap()
}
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
/// The response of `publication` stored by `name`, as it is stored.
fn response(storage: &Db, publication: &str, name: &str) -> Compressed {
    let stored = "SELECT encoding,raw_bytes,body FROM route_raw WHERE publication_id=? AND name=?";
    let row = storage.one_as::<(Encoding, i64, Vec<u8>)>(stored, [publication, name]);
    let (encoding, bytes, body) = row.unwrap().unwrap();
    Compressed {
        encoding,
        body,
        bytes: bytes as usize,
    }
}
/// Today where the DSP is, as its window counts back from.
fn today(db: &Store, id: &str) -> jiff::civil::Date {
    let zone = dispatch_core::foundation::clock::zone(&db.find_dsp(id).unwrap().timezone).unwrap();
    dispatch_core::foundation::clock::today(&zone)
}
/// How long the DSP keeps its route data, as Routes declares it.
fn retention() -> &'static Section {
    let mut sections = dispatch_routes::FEATURE.settings.iter();
    sections.find(|s| s.id == "routes.retention").unwrap()
}

#[tokio::test]
async fn a_day_is_published_into_normalized_rows_with_its_raw_responses() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let mut capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    // A future nonempty driver location must never get into the archive, even from the
    // browser fallback. Preserve the rest of the original responses including event locations.
    let expected = capture.clone();
    let point = json!({"latitude": 43.13, "longitude": -123.62});
    for list in [
        &mut capture.lists.summaries,
        &mut capture.lists.route_summaries,
    ] {
        list["transporters"][0]["lastLocation"] = point.clone();
    }
    // The spelling of fields the adapter doesn't know must survive the location edit too.
    let unknown = r#""future": { "value": 1.23000, "label": "\u0061" }, "#;
    for (index, item) in capture.itineraries.iter_mut().enumerate() {
        let mut body: Value = serde_json::from_str(&item.detail.text().unwrap()).unwrap();
        body["transporters"][0]["lastLocation"] = point.clone();
        let mut text = body.to_string();
        text.insert_str(1, unknown);
        item.detail = if index == 0 {
            sent(&text)
        } else {
            Compressed::of_text(&text).unwrap()
        };
    }
    let job = publish(&state, &db, &id, "first", "2026-09-25", &capture).await;
    let queued = db.job_row(&job, Some(&id)).unwrap();
    assert_eq!(queued.kind.as_str(), "cortex.routes.collect");
    let storage = db.routes_db(&id).unwrap();
    let publication = storage
        .one("SELECT * FROM route_publications WHERE job_id=?", [&job])
        .unwrap()
        .unwrap();
    assert_eq!(publication["active"], 1);
    assert_eq!(publication["day"], "2026-09-25");
    assert_eq!(publication["mode"], "final");
    assert_eq!(publication["route_count"], 2);
    assert_eq!(publication["itinerary_count"], 2);
    assert_eq!(publication["stop_count"], 4);
    assert_eq!(publication["task_count"], 8);
    let pid = s(&publication, "id");
    // Of the packages only those left undelivered have a row, with the tracking id, the driver and
    // the outcome: the rest, and the stops, are in the responses.
    for table in ["stops", "package_days", "addresses", "staged_addresses"] {
        let rows = count(&db, &id, &format!("SELECT count(*) FROM {table}"));
        assert_eq!(rows, 0, "{table}");
    }
    let tasks = storage
        .all(
            "SELECT task_id,tracking_id,task_state,transporter_id,latitude FROM tasks \
             WHERE publication_id=?",
            [pid],
        )
        .unwrap();
    assert_eq!(
        tasks,
        [json!({"task_id":"task-14","tracking_id":"TBA000000000002",
            "task_state":"UNDELIVERABLE","transporter_id":"driver-2","latitude":34.01})]
    );
    // A task's recent events are kept as [time, state, context] triples.
    let events: Value = serde_json::from_str(s(
        &storage
            .one(
                "SELECT events FROM tasks WHERE publication_id=? AND task_id='task-14'",
                [pid],
            )
            .unwrap()
            .unwrap(),
        "events",
    ))
    .unwrap();
    assert_eq!(events.as_array().map(Vec::len), Some(1));
    assert!(events[0][0].as_i64().unwrap() > 0);
    assert_eq!(events[0][1], "UNDELIVERABLE");
    assert_eq!(events[0][2], "NONE");
    // The day summary adds the tasks up.
    let day = storage
        .one(
            "SELECT delivered,picked_up,not_delivered,removed,stops_total,stops_completed,departed_at \
             FROM driver_days WHERE publication_id=? AND transporter_id='driver-2'",
            [pid],
        )
        .unwrap()
        .unwrap();
    assert_eq!(day["delivered"], 1);
    assert_eq!(day["picked_up"], 2);
    assert_eq!(day["not_delivered"], 1);
    assert_eq!(day["removed"], 1);
    assert_eq!(day["stops_completed"], 2);
    assert!(day["departed_at"].as_i64().unwrap() > 0);
    // Drivers are shared across days; the stored responses are what was sent, packed here.
    assert_eq!(count(&db, &id, "SELECT count(*) FROM drivers"), 2);
    let names = "SELECT name,encoding FROM route_raw WHERE publication_id=? ORDER BY name";
    assert_eq!(
        storage
            .query_as::<(String, Encoding)>(names, [pid])
            .unwrap(),
        [
            "itinerary:itinerary-1",
            "itinerary:itinerary-2",
            "route_summaries",
            "summaries"
        ]
        .map(|name| (name.to_owned(), Encoding::Zstd))
    );
    let text = |name: &str| response(&storage, pid, name).text().unwrap();
    let list: Value = serde_json::from_str(&text("summaries")).unwrap();
    assert_eq!(list, expected.lists.summaries);
    assert_eq!(
        serde_json::from_str::<Value>(&text("route_summaries")).unwrap(),
        expected.lists.route_summaries
    );
    for item in expected.itineraries {
        let mut original = item.detail.text().unwrap();
        original.insert_str(1, unknown);
        assert_eq!(text(&format!("itinerary:{}", item.id)), original);
    }
    // The views read the publication and its drivers.
    let days = db.route_days(&id).unwrap();
    assert_eq!(days.station, "TST1");
    assert_eq!(days.days.len(), 1);
    assert_eq!(days.days[0].task_count, 8);
    let view = db.route_day(&id, "2026-09-25").unwrap().unwrap();
    assert_eq!(view.itineraries.len(), 2);
    assert_eq!(view.itineraries[0].driver_name, "Fixture Driver");
    assert_eq!(view.itineraries[0].delivered, 2);
    assert_eq!(view.itineraries[1].not_delivered, 1);
    assert!(db.route_day(&id, "2026-09-24").unwrap().is_none());
    // Breaks and unknown stops have rows of their own; the views join them.
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM breaks WHERE planned=0"),
        2
    );
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM breaks WHERE planned=1"),
        2
    );
    assert_eq!(count(&db, &id, "SELECT count(*) FROM unknown_stops"), 2);
    let detail = db
        .route_itinerary(&id, "2026-09-25", "itinerary-2")
        .unwrap()
        .unwrap();
    // Its stops in their order, each where its response says it is, with its own tasks: the
    // delivered one beside the undelivered one.
    let stops = detail.stops.unwrap();
    let places: Vec<_> = (stops.iter())
        .map(|stop| {
            let at = stop.address.as_ref().unwrap();
            (stop.stop_id.as_str(), at.address_id.as_str(), &at.address1)
        })
        .collect();
    assert_eq!(
        places,
        [
            ("stop-2-1", "station", &None),
            ("stop-2-2", "address-1", &Some("100 Example St".into())),
        ]
    );
    let at = stops[1].address.as_ref().unwrap();
    assert_eq!(
        (at.city.as_deref(), at.postal_code.as_deref()),
        (Some("Fixture"), Some("90000"))
    );
    assert_eq!((at.latitude, at.longitude), (Some(34.01), Some(-118.0)));
    let read: Vec<_> = (stops[1].tasks.iter())
        .map(|task| {
            (
                task.task_id.as_str(),
                task.task_state.as_deref(),
                task.tracking_id.as_deref(),
                task.active,
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            ("task-13", Some("DELIVERED"), Some("TBA000000000001"), true),
            (
                "task-14",
                Some("UNDELIVERABLE"),
                Some("TBA000000000002"),
                true
            ),
        ]
    );
    assert_eq!(detail.breaks.len(), 2);
    assert_eq!(detail.unknown_stops.len(), 1);
    let removed = detail.inactive_tasks.unwrap();
    assert_eq!(removed.len(), 1);
    assert!(!removed[0].active);
    assert!(
        db.route_itinerary(&id, "2026-09-25", "nope")
            .unwrap()
            .is_none()
    );
    // An itinerary whose every task was delivered or picked up reads them all.
    let other = db
        .route_itinerary(&id, "2026-09-25", "itinerary-1")
        .unwrap()
        .unwrap();
    let tasks: usize = (other.stops.iter().flatten())
        .map(|stop| stop.tasks.len())
        .sum();
    assert_eq!(tasks, 4);
}

#[tokio::test]
async fn a_reprocess_rebuilds_every_row_from_the_stored_responses() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    publish(&state, &db, &id, "first", "2026-09-25", &capture).await;
    let before = db.route_days(&id).unwrap().days.remove(0);
    let storage = db.routes_db(&id).unwrap();
    for table in ["tasks", "breaks", "unknown_stops", "driver_days"] {
        storage.exec(&format!("DELETE FROM {table}"), []).unwrap();
    }
    // With its stops and every package, as a day an earlier release saved is.
    rows_of_a_release_before(&storage, &before.id);
    storage
        .exec(
            "UPDATE route_publications SET stop_count=0,task_count=0,adapter_version=3",
            [],
        )
        .unwrap();
    let result = db.reprocess_routes(&id, None).unwrap();
    assert_eq!(result.publications.len(), 1);
    assert_eq!(result.publications[0].stop_count, before.stop_count);
    assert_eq!(result.publications[0].task_count, before.task_count);
    // Rebuilt as a day is staged: a row for the one task left undelivered, and the others read from
    // their responses, as its stops are.
    assert_eq!(count(&db, &id, "SELECT count(*) FROM tasks"), 1);
    // The rows a rebuild doesn't write again are the upkeep's to delete.
    sweep(&db, &id);
    for table in ["stops", "package_days"] {
        let rows = count(&db, &id, &format!("SELECT count(*) FROM {table}"));
        assert_eq!(rows, 0, "{table}");
    }
    let read = |itinerary: &str| {
        let detail = db.route_itinerary(&id, "2026-09-25", itinerary).unwrap();
        (detail.unwrap().stops.iter().flatten())
            .map(|stop| stop.tasks.len())
            .sum::<usize>()
    };
    assert_eq!((read("itinerary-1"), read("itinerary-2")), (4, 4));
    assert_eq!(count(&db, &id, "SELECT count(*) FROM breaks"), 4);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM unknown_stops"), 2);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM driver_days"), 2);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM route_raw"), 4);
    assert!(
        storage
            .all("PRAGMA foreign_key_check", [])
            .unwrap()
            .is_empty()
    );
    // A day without a publication rebuilds nothing.
    assert!(
        db.reprocess_routes(&id, Some("2026-09-24"))
            .unwrap()
            .publications
            .is_empty()
    );
    assert!(db.reprocess_routes(&id, Some("bad")).is_err());
}

/// A driver a prior shaper staged, absent from the current capture. They must never be merged when
/// replay rebuilds that capture's staging.
fn omitted_shared_staging(storage: &dispatch_core::db::Db, publication: &str) {
    storage
        .exec(
            "INSERT INTO staged_drivers(publication_id,transporter_id,first_name,person_type) \
             VALUES (?,'driver-2','Obsolete','[]')",
            [publication],
        )
        .unwrap();
}

/// Every persisted row, with raw response bytes compared too (Db's JSON reader omits blobs).
fn replay_storage_rows(storage: &dispatch_core::db::Db) -> Vec<(String, Vec<Value>)> {
    storage
        .all(
            "SELECT name FROM sqlite_schema WHERE type='table' AND name NOT LIKE 'sqlite_%' \
             ORDER BY name",
            [],
        )
        .unwrap()
        .into_iter()
        .map(|row| {
            let table = s(&row, "name").to_owned();
            let query = if table == "route_raw" {
                "SELECT publication_id,name,encoding,raw_bytes,hex(body) body FROM route_raw \
                 ORDER BY publication_id,name"
                    .to_owned()
            } else {
                format!(
                    "SELECT * FROM \"{}\" ORDER BY rowid",
                    table.replace('"', "\"\"")
                )
            };
            let rows = storage.all(&query, []).unwrap();
            (table, rows)
        })
        .collect()
}

#[tokio::test]
async fn a_reprocess_rebuilds_shared_staging_without_replaying_omitted_keys() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let day = "2026-09-24";
    let mut capture = routes::fixture(&request(day, Mode::Final)).unwrap();
    capture.itineraries.truncate(1);
    capture.lists.summaries["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    // Replaying this day shapes no second itinerary's driver.
    publish(&state, &db, &id, "replay", day, &capture).await;
    let storage = db.routes_db(&id).unwrap();
    let publication = storage
        .one(
            "SELECT id FROM route_publications WHERE day=? AND active=1",
            [day],
        )
        .unwrap()
        .unwrap();
    omitted_shared_staging(&storage, s(&publication, "id"));

    // A later day's actual publication supplies the name the omitted driver must keep.
    let mut later = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    later.lists.summaries["transporters"][1]["firstName"] = json!("Current");
    publish(&state, &db, &id, "later", "2026-09-25", &later).await;

    // An unfinished publication, cancelled before activation, owns separate staging.
    let jobs = db
        .enqueue_routes(&id, None, "cancelled", Some(day), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    let cancelled = stage(
        &state,
        &db,
        &id,
        job,
        renamed(
            &routes::fixture(&request(day, Mode::Final)).unwrap(),
            "Cancelled",
        ),
    )
    .await
    .unwrap();
    common::set_job_status(&db, job, "cancelled").unwrap();
    let staged = |publication: &str| {
        storage
            .all(
                "SELECT * FROM staged_drivers WHERE publication_id=? ORDER BY rowid",
                [publication],
            )
            .unwrap()
    };
    let cancelled = s(&cancelled.data, "publication");
    let unconsumed = staged(cancelled);
    assert!(!unconsumed.is_empty());

    // Another DSP uses the same driver keys. Replaying this DSP changes none of it.
    let owner = common::platform_owner(&db);
    let other = db
        .new_dsp("Other fixture", "UTC", &owner, false)
        .unwrap()
        .id;
    station(&db, &other);
    db.set_feature(&other, "routes", true, &owner).unwrap();
    let other_storage = db.routes_db(&other).unwrap();
    let jobs = db
        .enqueue_routes(&other, None, "other", Some(day), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    let other_staged = stage(&state, &db, &other, job, capture.clone())
        .await
        .unwrap();
    omitted_shared_staging(&other_storage, s(&other_staged.data, "publication"));
    let other_before = replay_storage_rows(&other_storage);
    let raw_before = storage
        .all(
            "SELECT publication_id,name,encoding,raw_bytes,hex(body) body FROM route_raw \
         ORDER BY publication_id,name",
            [],
        )
        .unwrap();

    for _ in 0..2 {
        let replayed = db.reprocess_routes(&id, Some(day)).unwrap();
        assert_eq!(replayed.publications.len(), 1);
        assert_eq!(replayed.publications[0].itinerary_count, 1);
        let driver = "SELECT first_name FROM drivers WHERE transporter_id='driver-2'";
        assert_eq!(
            storage.one(driver, []).unwrap(),
            Some(json!({"first_name":"Current"}))
        );
        assert_eq!(staged(cancelled), unconsumed);
        assert!(staged(s(&publication, "id")).is_empty());
        assert_eq!(replay_storage_rows(&other_storage), other_before);
        assert_eq!(
            storage
                .all(
                    "SELECT publication_id,name,encoding,raw_bytes,hex(body) body FROM route_raw \
             ORDER BY publication_id,name",
                    [],
                )
                .unwrap(),
            raw_before
        );
    }
    assert_eq!(db.route_days(&id).unwrap().days.len(), 2);
    assert_eq!(
        storage
            .count(
                "SELECT count(*) FROM route_publications WHERE id=? AND active=0",
                [cancelled]
            )
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn a_failed_reprocess_restores_rows_and_staging_and_needs_only_inline_responses() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let day = "2026-09-25";
    let capture = routes::fixture(&request(day, Mode::Final)).unwrap();
    publish(&state, &db, &id, "replay", day, &capture).await;
    let storage = db.routes_db(&id).unwrap();
    let publication = storage
        .one("SELECT id FROM route_publications WHERE active=1", [])
        .unwrap()
        .unwrap();
    // An extra key models staging a previous reader left, a driver no raw response names.
    storage
        .exec(
            "INSERT INTO staged_drivers(publication_id,transporter_id,first_name,person_type) \
         VALUES (?,'omitted','Old','[]')",
            [s(&publication, "id")],
        )
        .unwrap();
    let before = replay_storage_rows(&storage);
    // Fail after the fresh staging was shared, but before the day transaction commits.
    storage.0.execute_batch(
        "CREATE TEMP TRIGGER refuse_reprocess BEFORE UPDATE OF adapter_version ON route_publications \
         BEGIN SELECT RAISE(ABORT,'fixture reprocess refused'); END;",
    ).unwrap();
    let error = db.reprocess_routes(&id, Some(day)).unwrap_err();
    assert!(
        std::error::Error::source(&error)
            .unwrap()
            .to_string()
            .contains("fixture reprocess refused")
    );
    assert_eq!(replay_storage_rows(&storage), before);
    storage
        .0
        .execute_batch("DROP TRIGGER refuse_reprocess")
        .unwrap();

    // Corrupt and missing legacy inline responses refuse before any rows or staging change.
    let raw = response(&storage, s(&publication, "id"), "itinerary:itinerary-1");
    storage.exec(
        "UPDATE route_raw SET body=x'00' WHERE publication_id=? AND name='itinerary:itinerary-1'",
        [s(&publication, "id")],
    ).unwrap();
    let corrupt = replay_storage_rows(&storage);
    assert_eq!(
        db.reprocess_routes(&id, Some(day)).unwrap_err().code,
        "operation_failed"
    );
    assert_eq!(replay_storage_rows(&storage), corrupt);
    storage
        .exec(
            "DELETE FROM route_raw WHERE publication_id=? AND name='itinerary:itinerary-1'",
            [s(&publication, "id")],
        )
        .unwrap();
    let missing = replay_storage_rows(&storage);
    assert_eq!(
        db.reprocess_routes(&id, Some(day)).unwrap_err().code,
        "routes_capture_invalid"
    );
    assert_eq!(replay_storage_rows(&storage), missing);
    storage
        .exec(
            "INSERT INTO route_raw(publication_id,name,encoding,raw_bytes,body) \
         VALUES (?,'itinerary:itinerary-1',?,?,?)",
            rusqlite::params![
                s(&publication, "id"),
                raw.encoding,
                raw.bytes as i64,
                raw.body
            ],
        )
        .unwrap();
    assert_eq!(replay_storage_rows(&storage), before);
    // Restored inline bytes are sufficient: no format, sidecar or metadata migration is needed.
    assert_eq!(
        db.reprocess_routes(&id, Some(day))
            .unwrap()
            .publications
            .len(),
        1
    );
    assert_eq!(
        db.route_day(&id, day).unwrap().unwrap().itineraries.len(),
        2
    );
    assert_eq!(count(&db, &id, "SELECT count(*) FROM staged_drivers"), 0);
    assert!(
        storage
            .all("PRAGMA foreign_key_check", [])
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn mismatched_incomplete_and_oversized_captures_fail_before_changing_publications() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    // An itinerary that is not the one listed is refused before anything is stored.
    let mut swapped = capture.clone();
    swapped.itineraries.swap(0, 1);
    let jobs = db
        .enqueue_routes(&id, None, "swapped", Some("2026-09-25"), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    let error = stage(&state, &db, &id, job, swapped)
        .await
        .map(drop)
        .unwrap_err();
    assert_eq!(error.code, "routes_scope_mismatch");
    common::set_job_status(&db, job, "failed").unwrap();
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM route_publications"),
        0
    );
    // A staged day missing an itinerary is never made active.
    let jobs = db
        .enqueue_routes(&id, None, "partial", Some("2026-09-25"), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    let staged = stage(&state, &db, &id, job, capture.clone()).await.unwrap();
    db.routes_db(&id)
        .unwrap()
        .exec(
            "DELETE FROM itineraries WHERE itinerary_id='itinerary-2'",
            [],
        )
        .unwrap();
    let error = publish_staged(&db, &id, job, staged).unwrap_err();
    assert_eq!(error.code, "routes_capture_invalid");
    common::set_job_status(&db, job, "failed").unwrap();
    assert_eq!(
        count(
            &db,
            &id,
            "SELECT count(*) FROM route_publications WHERE active=1"
        ),
        0
    );
    assert!(db.route_days(&id).unwrap().days.is_empty());

    publish(&state, &db, &id, "ordinary", "2026-09-25", &capture).await;
    let before = count(&db, &id, "SELECT count(*) FROM tasks");
    db.routes_db(&id)
        .unwrap()
        .exec(
            "UPDATE route_raw SET raw_bytes=? WHERE name LIKE 'itinerary:%'",
            [routes::MAX_CAPTURE_BYTES as i64],
        )
        .unwrap();
    let error = db.reprocess_routes(&id, None).unwrap_err();
    assert_eq!(error.code, "routes_source_too_large");
    assert_eq!(count(&db, &id, "SELECT count(*) FROM tasks"), before);
}

#[tokio::test]
async fn a_package_moved_between_drivers_is_read_under_each() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let mut capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    // The second driver delivered task-13; the first driver's itinerary lists it as
    // removed from their route, as Amazon lists a rescued package.
    let second: Value =
        serde_json::from_str(&capture.itineraries[1].detail.text().unwrap()).unwrap();
    let rescued = second["itineraryDetails"]["stops"][1]["tasks"][0].clone();
    assert_eq!(rescued["taskId"], "task-13");
    let mut first: Value =
        serde_json::from_str(&capture.itineraries[0].detail.text().unwrap()).unwrap();
    first["itineraryDetails"]["inactiveTasks"]
        .as_array_mut()
        .unwrap()
        .push(rescued);
    capture.itineraries[0].detail = Compressed::of_text(&first.to_string()).unwrap();
    publish(&state, &db, &id, "rescue", "2026-09-25", &capture).await;
    // The task is under each itinerary: removed from the first's route, and delivered on the
    // second's.
    let read =
        |itinerary: &str| (db.route_itinerary(&id, "2026-09-25", itinerary).unwrap()).unwrap();
    let (first, second) = (read("itinerary-1"), read("itinerary-2"));
    let removed: Vec<_> = (first.inactive_tasks.iter().flatten())
        .filter(|task| task.task_id == "task-13")
        .map(|task| (task.task_state.as_deref(), task.active))
        .collect();
    assert_eq!(removed, [(Some("DELIVERED"), false)]);
    assert_eq!(
        db.routes_db(&id)
            .unwrap()
            .all("SELECT removed FROM driver_days ORDER BY itinerary_id", [])
            .unwrap(),
        [json!({"removed":2}), json!({"removed":1})]
    );
    // The delivery counts where it happened, and the tasks read agree with the day summary.
    let view = db.route_day(&id, "2026-09-25").unwrap().unwrap();
    let delivered: i64 = view.itineraries.iter().map(|i| i.delivered).sum();
    let read = [&first, &second]
        .iter()
        .flat_map(|itinerary| itinerary.stops.iter().flatten())
        .flat_map(|stop| &stop.tasks)
        .filter(|task| {
            task.task_type.as_deref() == Some("DROP_OFF")
                && task.task_state.as_deref() == Some("DELIVERED")
        })
        .count();
    assert_eq!(read as i64, delivered);
}

/// `capture` naming its first driver anew, as a later read might.
fn renamed(capture: &Capture, name: &str) -> Capture {
    let mut renamed = capture.clone();
    renamed.lists.summaries["transporters"][0]["firstName"] = json!(name);
    renamed
}
#[tokio::test]
async fn a_later_read_of_a_day_replaces_an_earlier_one_in_either_order_and_keeps_shared_rows() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    let first = publish(&state, &db, &id, "first", "2026-09-25", &capture).await;
    let mut again = renamed(&capture, "Newer");
    again.itineraries.truncate(1);
    again.lists.summaries["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    again.lists.started_at += 1000;
    again.lists.finished_at += 2000;
    let second = publish(&state, &db, &id, "second", "2026-09-25", &again).await;
    assert_ne!(first, second);
    // A read collected before the day's own changes nothing, though it arrives after it: not
    // the day, nor the drivers the days share. Nor does one collected later that never becomes
    // the day's read, its job ended before publishing.
    let mut earlier = renamed(&capture, "Older");
    earlier.lists.finished_at += 1000;
    publish(&state, &db, &id, "earlier", "2026-09-25", &earlier).await;
    let mut unfinished = renamed(&capture, "Unfinished");
    unfinished.lists.finished_at += 3000;
    let jobs = db
        .enqueue_routes(&id, None, "unfinished", Some("2026-09-25"), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    stage(&state, &db, &id, job, unfinished).await.unwrap();
    common::set_job_status(&db, job, "failed").unwrap();
    let storage = db.routes_db(&id).unwrap();
    let driver = "SELECT first_name FROM drivers WHERE transporter_id='driver-1'";
    assert_eq!(
        storage.one(driver, []).unwrap(),
        Some(json!({"first_name":"Newer"}))
    );
    // Readers see only the later read at once; the sweep deletes the others in steps.
    let days = db.route_days(&id).unwrap();
    assert_eq!(days.days.len(), 1);
    assert_eq!(days.days[0].itinerary_count, 1);
    assert_eq!(
        count(
            &db,
            &id,
            "SELECT count(*) FROM route_publications WHERE active=0"
        ),
        3
    );
    assert!(sweep(&db, &id) > 1);
    let publications = storage
        .all(
            "SELECT job_id,active,itinerary_count FROM route_publications",
            [],
        )
        .unwrap();
    assert_eq!(
        publications,
        vec![json!({"job_id":second,"active":1,"itinerary_count":1})]
    );
    // Rows under the replaced publication went with it; shared rows stayed.
    assert_eq!(count(&db, &id, "SELECT count(*) FROM itineraries"), 1);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM tasks"), 0);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM driver_days"), 1);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM route_raw"), 3);
    assert_eq!(count(&db, &id, "SELECT count(*) FROM drivers"), 2);
    assert!(
        storage
            .all("PRAGMA foreign_key_check", [])
            .unwrap()
            .is_empty()
    );
    // A capture for another day or station is refused.
    let other = routes::fixture(&request("2026-09-24", Mode::Final)).unwrap();
    let jobs = db
        .enqueue_routes(&id, None, "third", Some("2026-09-25"), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id");
    let refused = stage(&state, &db, &id, job, other)
        .await
        .map(drop)
        .unwrap_err();
    assert_eq!(refused.code, "routes_scope_mismatch");
}

#[tokio::test]
async fn a_schedule_queues_recent_days_without_a_final_publication() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    // The bootstrapped DSP keeps UTC, so its days are UTC days.
    let today =
        dispatch_core::foundation::clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now())
            .date();
    let day = |back: i64| (today - back.days()).to_string();
    let jobs = db.routes_jobs(&id, Mode::Final).unwrap();
    // Yesterday first, then the days before, at most four per run.
    assert_eq!(jobs.len(), dispatch_routes::MAX_JOBS_PER_RUN);
    assert_eq!(jobs[0].0, format!("routes:{}", day(1)));
    assert_eq!(jobs[0].1["date"], day(1));
    assert_eq!(jobs[0].1["mode"], "final");
    assert_eq!(jobs[0].1["station"], "TST1");
    assert_eq!(jobs[3].0, format!("routes:{}", day(4)));
    // A published day is not asked for again.
    let capture = routes::fixture(&request(&day(1), Mode::Final)).unwrap();
    publish(&state, &db, &id, "yesterday", &day(1), &capture).await;
    let jobs = db.routes_jobs(&id, Mode::Final).unwrap();
    assert_eq!(jobs[0].0, format!("routes:{}", day(2)));
    assert!(
        jobs.iter()
            .all(|(key, _)| key != &format!("routes:{}", day(1)))
    );
    // A snapshot of today is a different reading and leaves the schedule's view alone.
    let snapshot = routes::fixture(&request(&day(0), Mode::Snapshot)).unwrap();
    publish(&state, &db, &id, "today", &day(0), &snapshot).await;
    assert_eq!(db.route_days(&id).unwrap().days.len(), 2);
    assert_eq!(
        db.routes_jobs(&id, Mode::Final).unwrap()[0].0,
        format!("routes:{}", day(2))
    );
}

#[tokio::test]
async fn a_schedule_of_today_reads_it_so_far_and_leaves_its_final_read_to_the_next_day() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    db.enable_all_features(&id).unwrap();
    // The bootstrapped DSP keeps UTC, so its days are UTC days.
    let today =
        dispatch_core::foundation::clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now())
            .date();
    let day = |back: i64| (today - back.days()).to_string();
    // A DSP's daily schedule of `collection`, run once as it falls due: the requests it
    // queued, newest day first.
    let run = |collection: &str| -> Vec<Value> {
        let rule = json!({"collects":collection,"kind":"times","days":[0,1,2,3,4,5,6],
            "times":["09:00"]});
        let saved = common::schedule(&db, &id, "routes", json!([rule])).unwrap();
        let key = saved.rules[0].id.clone().unwrap();
        common::schedule_due_at(&db, &id, &key, "2026-01-01T00:00:00.000Z").unwrap();
        db.schedule_due(&id).unwrap();
        let mut queued: Vec<Value> = db
            .active_job_ids(&id, routes::JOB_KIND)
            .unwrap()
            .iter()
            .map(|job| serde_json::from_str(&db.job_row(job, Some(&id)).unwrap().request).unwrap())
            .collect();
        queued.sort_by(|a, b| b["date"].as_str().cmp(&a["date"].as_str()));
        common::set_every_status(&db, "succeeded").unwrap();
        queued
    };
    let read = |request: &Value| (request["mode"].clone(), request["date"].clone());

    // Today so far: today alone, read as it stands.
    let queued = run("routes_today");
    assert_eq!(queued.len(), 1);
    assert_eq!(read(&queued[0]), (json!("snapshot"), json!(day(0))));

    // Yesterday, read so far while it was today, is still read whole by a schedule of
    // yesterday.
    let so_far = serde_json::to_value(request(&day(1), Mode::Snapshot)).unwrap();
    let jobs = db
        .enqueue_batch(&id, None, &[("so-far".into(), cortex::PROVIDER, so_far)])
        .unwrap();
    let capture = routes::fixture(&request(&day(1), Mode::Snapshot)).unwrap();
    finish(&state, &db, &id, &jobs[0].id, &capture).await;
    assert_eq!(db.route_days(&id).unwrap().days[0].mode, "snapshot");
    let queued = run("routes");
    assert_eq!(read(&queued[0]), (json!("final"), json!(day(1))));
}

#[test]
fn collection_requests_need_a_station_and_an_allowed_day() {
    install();
    let (_root, db, id) = common::bootstrapped();
    common::ready_connection(&db, &id, cortex::PROVIDER).unwrap();
    let refused = db.enqueue_routes(&id, None, "k", None, Mode::Final, 1);
    assert_eq!(refused.unwrap_err().code, "routes_station_required");
    assert_eq!(
        db.routes_schedule_ready(&id).unwrap_err().code,
        "routes_station_required"
    );
    db.set_profile(
        &id,
        json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
    )
    .unwrap();
    assert!(db.routes_schedule_ready(&id).is_ok());
    // Today cannot be read as final, and a snapshot reads today only, one day at a time.
    let today =
        dispatch_core::foundation::clock::local(&jiff::tz::TimeZone::UTC, dispatch_core::db::now())
            .date()
            .to_string();
    assert_eq!(
        db.enqueue_routes(&id, None, "k", Some(&today), Mode::Final, 1)
            .unwrap_err()
            .code,
        "routes_day_not_available"
    );
    assert_eq!(
        db.enqueue_routes(&id, None, "k", Some("2026-01-01"), Mode::Snapshot, 1)
            .unwrap_err()
            .code,
        "routes_day_not_available"
    );
    assert_eq!(
        db.enqueue_routes(&id, None, "k", None, Mode::Snapshot, 2)
            .unwrap_err()
            .code,
        "invalid_input"
    );
    // Several days queue one job each under the key, newest first.
    let jobs = db
        .enqueue_routes(&id, None, "range", Some("2026-01-05"), Mode::Final, 3)
        .unwrap();
    assert_eq!(jobs.as_array().unwrap().len(), 3);
}

/// Gives `publication` rows as a release before wrote them, which this one only deletes: a stop, a
/// staged address the days share, packages delivered, picked up and taken off a route, and more
/// packages' itineraries than one step deletes.
fn rows_of_a_release_before(storage: &Db, publication: &str) {
    for insert in [
        "INSERT INTO stops(publication_id,day,itinerary_id,stop_id,flags) \
         VALUES (?,'2026-09-25','itinerary-2','stop-2-2','[]')",
        "INSERT INTO staged_addresses(publication_id,address_id) VALUES (?,'address-1')",
        "INSERT INTO tasks(publication_id,day,itinerary_id,stop_id,transporter_id,events,\
         task_id,task_type,task_state,active) \
         SELECT ?,'2026-09-25','itinerary-2','stop-2-2','driver-2','[]',* FROM (VALUES \
         ('delivered','DROP_OFF','DELIVERED',1),('picked-up','PICK_UP','PICKED_UP',1),\
         ('removed','DROP_OFF','UNDELIVERABLE',0))",
        "WITH RECURSIVE package(n) AS (VALUES (0) UNION ALL SELECT n+1 FROM package WHERE n<2000) \
         INSERT INTO package_days(publication_id,itinerary_id,tracking_id) \
         SELECT ?,'itinerary-2',n FROM package",
    ] {
        storage.exec(insert, [publication]).unwrap();
    }
}

#[tokio::test]
async fn the_sweep_keeps_a_running_jobs_day_and_deletes_what_no_reader_sees() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    let jobs = db
        .enqueue_routes(&id, None, "staging", Some("2026-09-25"), Mode::Final, 1)
        .unwrap();
    let job = s(&jobs[0], "id").to_owned();
    stage(&state, &db, &id, &job, capture.clone())
        .await
        .unwrap();
    // Its job still runs: the staged day is being written, not abandoned.
    assert_eq!(sweep(&db, &id), 0);
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM route_publications"),
        1
    );
    assert!(db.route_days(&id).unwrap().days.is_empty());
    // A retry starts over: the first attempt's staged day is detached from the job and
    // swept in steps, while the new one, its job running again, stays.
    common::set_job_status(&db, &job, "queued").unwrap();
    stage(&state, &db, &id, &job, capture.clone())
        .await
        .unwrap();
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM route_publications"),
        2
    );
    assert!(sweep(&db, &id) > 1);
    assert_eq!(
        db.routes_db(&id)
            .unwrap()
            .all("SELECT job_id FROM route_publications", [])
            .unwrap(),
        vec![json!({"job_id": job})]
    );
    // Once the job has ended without publishing, the sweep removes every row of it, those only a
    // release before wrote among them.
    common::set_job_status(&db, &job, "failed").unwrap();
    {
        let storage = db.routes_db(&id).unwrap();
        let staged = storage.one("SELECT id FROM route_publications", []);
        rows_of_a_release_before(&storage, s(&staged.unwrap().unwrap(), "id"));
    }
    assert!(sweep(&db, &id) > 1);
    for table in [
        "route_publications",
        "routes",
        "itineraries",
        "stops",
        "package_days",
        "tasks",
        "driver_days",
        "breaks",
        "unknown_stops",
        "route_raw",
        "staged_addresses",
        "staged_drivers",
    ] {
        assert_eq!(
            count(&db, &id, &format!("SELECT count(*) FROM {table}")),
            0,
            "{table}"
        );
    }
}

#[tokio::test]
async fn a_day_a_release_before_saved_is_trimmed_in_steps_to_the_rows_that_are_read() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let storage = db.routes_db(&id).unwrap();
    // The first day's work phones are still to be extracted.
    let days = [("2026-09-24", 2), ("2026-09-25", 3)];
    for (day, version) in days {
        let capture = routes::fixture(&request(day, Mode::Final)).unwrap();
        publish(&state, &db, &id, day, day, &capture).await;
        let publication = db.route_day(&id, day).unwrap().unwrap().publication.id;
        rows_of_a_release_before(&storage, &publication);
        let set = "UPDATE route_publications SET adapter_version=? WHERE id=?";
        storage
            .exec(set, rusqlite::params![version, publication])
            .unwrap();
    }
    let held = || {
        days.map(|(day, _)| {
            let rows = |table: &str| {
                let of_day = format!(
                    "SELECT count(*) FROM {table} t JOIN route_publications p \
                     ON p.id=t.publication_id WHERE p.day=?"
                );
                storage.count(&of_day, [day]).unwrap()
            };
            ["package_days", "stops", "tasks"].map(rows)
        })
    };
    assert_eq!(held(), [[2001, 1, 4]; 2]);
    // Two steps for the packages' itineraries, one for each other table and one to mark the day.
    assert_eq!(sweep(&db, &id), 5);
    assert_eq!(held(), [[2001, 1, 4], [0, 0, 1]]);
    assert_eq!(
        storage
            .all(
                "SELECT p.adapter_version,t.task_id FROM route_publications p \
                 JOIN tasks t ON t.publication_id=p.id WHERE p.day='2026-09-25'",
                [],
            )
            .unwrap(),
        [json!({"adapter_version":4,"task_id":"task-14"})]
    );
}

#[tokio::test]
async fn a_retention_window_retires_older_days_only_while_routes_are_on() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let actor = common::a_user(&db);
    db.set_feature(&id, "routes", true, &actor).unwrap();
    let today = today(&db, &id);
    let old = (today - 40.days()).to_string();
    let recent = (today - 1.days()).to_string();
    for (key, day) in [("old", &old), ("recent", &recent)] {
        let capture = routes::fixture(&request(day, Mode::Final)).unwrap();
        publish(&state, &db, &id, key, day, &capture).await;
    }
    // Nothing is deleted by default.
    assert_eq!(db.expire_routes(&id).unwrap(), 0);
    // A window that passes a stored day asks first; the day its words name is the settings
    // module's own test, either side of midnight.
    let window = json!({"days": 30});
    assert!(matches!(
        settings::save(&db, &id, &actor, retention(), &window, 0, false).unwrap(),
        Saved::Confirm(_)
    ));
    assert_eq!(db.expire_routes(&id).unwrap(), 0);
    settings::save(&db, &id, &actor, retention(), &window, 0, true).unwrap();
    // A day the window has passed cannot be collected again.
    assert_eq!(
        db.enqueue_routes(&id, None, "again", Some(&old), Mode::Final, 1)
            .unwrap_err()
            .code,
        "routes_day_outside_retention"
    );
    // Switched off, routes keep everything; switched on, the old day is retired.
    db.set_feature(&id, "routes", false, &actor).unwrap();
    assert_eq!(db.expire_routes(&id).unwrap(), 0);
    db.set_feature(&id, "routes", true, &actor).unwrap();
    assert_eq!(db.expire_routes(&id).unwrap(), 1);
    let days = db.route_days(&id).unwrap();
    assert_eq!(
        days.days.iter().map(|d| d.day.as_str()).collect::<Vec<_>>(),
        [recent.as_str()]
    );
    assert!(sweep(&db, &id) > 1);
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM route_publications"),
        1
    );
    assert_eq!(
        count(
            &db,
            &id,
            &format!("SELECT count(*) FROM tasks WHERE day='{old}'")
        ),
        0
    );
    // Shared rows seen since stay; the recent day still shows them.
    assert_eq!(count(&db, &id, "SELECT count(*) FROM drivers"), 2);
    let actions: Vec<String> = common::audit_actions(&db, &id, "routes.");
    assert!(actions.contains(&"routes.data_expired".to_owned()));
    // Keeping every day again deletes nothing more, so it asks nothing.
    let every = json!({"days": null});
    assert!(matches!(
        settings::save(&db, &id, &actor, retention(), &every, 1, false).unwrap(),
        Saved::Saved { revision: 2, .. }
    ));
    assert_eq!(db.expire_routes(&id).unwrap(), 0);
}

#[tokio::test]
async fn a_day_whose_responses_are_as_amazon_sent_them_reads_and_rebuilds_the_same() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let day = "2026-09-25";
    let capture = routes::fixture(&request(day, Mode::Final)).unwrap();
    publish(&state, &db, &id, "first", day, &capture).await;
    let views = || {
        ["itinerary-1", "itinerary-2"].map(|itinerary| {
            let read = db.route_itinerary(&id, day, itinerary).unwrap();
            read.unwrap()
        })
    };
    let read = views();
    // As the release before stored them.
    let storage = db.routes_db(&id).unwrap();
    let publication = &read[0].publication.id;
    for name in [
        "summaries",
        "route_summaries",
        "itinerary:itinerary-1",
        "itinerary:itinerary-2",
    ] {
        let sent = sent(&response(&storage, publication, name).text().unwrap());
        storage
            .exec(
                "UPDATE route_raw SET encoding=?,body=? WHERE publication_id=? AND name=?",
                rusqlite::params![sent.encoding, sent.body, publication, name],
            )
            .unwrap();
    }
    assert_eq!(views(), read);
    db.reprocess_routes(&id, Some(day)).unwrap();
    assert_eq!(views(), read);
}

#[tokio::test]
async fn a_days_responses_go_after_ninety_days_and_its_rows_stay() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let actor = common::a_user(&db);
    let today = today(&db, &id);
    let day = |back: i64| (today - back.days()).to_string();
    let capture = |back| routes::fixture(&request(&day(back), Mode::Final)).unwrap();
    for back in [94, 92, 91, 90] {
        publish(&state, &db, &id, &day(back), &day(back), &capture(back)).await;
    }
    // The oldest's work phones were never extracted, and the next is still being saved.
    let storage = db.routes_db(&id).unwrap();
    let unextracted = "UPDATE route_publications SET adapter_version=2 WHERE day=?";
    storage.exec(unextracted, [day(94)]).unwrap();
    let jobs = db.enqueue_routes(&id, None, "saving", Some(&day(93)), Mode::Final, 1);
    let staged = stage(&state, &db, &id, s(&jobs.unwrap()[0], "id"), capture(93)).await;
    staged.unwrap();
    let held = || {
        [94, 93, 92, 91, 90].map(|back| {
            let of_day = "SELECT count(*) FROM route_raw r JOIN route_publications p \
                ON p.id=r.publication_id WHERE p.day=?";
            storage.count(of_day, [day(back)]).unwrap()
        })
    };
    let view = |back: i64| {
        let read = db.route_itinerary(&id, &day(back), "itinerary-2").unwrap();
        read.unwrap()
    };
    let whole = view(91);
    // Nothing goes while Routes is off.
    db.set_feature(&id, "routes", false, &actor).unwrap();
    db.expire_routes(&id).unwrap();
    assert_eq!(held(), [4; 5]);
    // On, a pass lets go of one day's, the oldest's first, its phones extracted or not, and never of
    // one ninety days back, though the DSP keeps every day.
    db.set_feature(&id, "routes", true, &actor).unwrap();
    for left in [
        [0, 4, 4, 4, 4],
        [0, 4, 0, 4, 4],
        [0, 4, 0, 0, 4],
        [0, 4, 0, 0, 4],
    ] {
        assert_eq!(db.expire_routes(&id).unwrap(), 0);
        assert_eq!(held(), left);
    }
    // The days are listed still, and read as they did but for their stops and removed packages,
    // which only their responses had.
    let without = RouteItineraryDetail {
        stops: None,
        inactive_tasks: None,
        ..whole
    };
    assert_eq!(view(91), without);
    assert!(view(90).stops.is_some());
    let listed = db.route_days(&id).unwrap().days;
    let listed: Vec<_> = listed.iter().map(|each| each.day.clone()).collect();
    assert_eq!(listed, [90, 91, 92, 94].map(day));
    // A rebuild of every day passes them over.
    let rebuilt = db.reprocess_routes(&id, None).unwrap().publications;
    let rebuilt: Vec<_> = rebuilt.iter().map(|each| each.day.clone()).collect();
    assert_eq!(rebuilt, [day(90)]);
    assert_eq!(view(91), without);
}

#[tokio::test]
async fn the_unread_rows_migration_counts_packages_taken_off_and_empties_the_addresses() {
    install();
    let (_root, db, id) = ready();
    let state = State::new(db.config.clone()).unwrap();
    let capture = routes::fixture(&request("2026-09-25", Mode::Final)).unwrap();
    publish(&state, &db, &id, "first", "2026-09-25", &capture).await;
    let storage = db.routes_db(&id).unwrap();
    // One driver's day has the count; the other's only the rows, as a release without it saved them.
    storage
        .exec(
            "UPDATE driver_days SET removed=NULL WHERE itinerary_id='itinerary-2'",
            [],
        )
        .unwrap();
    for task in ["task-21", "task-22"] {
        storage
            .exec(
                "INSERT INTO tasks(publication_id,day,itinerary_id,stop_id,task_id,transporter_id,\
                 events,active) SELECT id,day,'itinerary-2','',?,'driver-2','[]',0 \
                 FROM route_publications",
                [task],
            )
            .unwrap();
    }
    storage
        .exec(
            "INSERT INTO addresses(address_id,first_seen_day,last_seen_day) \
             VALUES ('address-1','2026-09-25','2026-09-25')",
            [],
        )
        .unwrap();
    storage
        .0
        .execute_batch(include_str!(
            "../../../migrations/routedata/0016_unread_rows.sql"
        ))
        .unwrap();
    let counted = "SELECT removed FROM driver_days ORDER BY itinerary_id";
    assert_eq!(
        storage.all(counted, []).unwrap(),
        [json!({"removed":1}), json!({"removed":2})]
    );
    assert_eq!(count(&db, &id, "SELECT count(*) FROM addresses"), 0);
}

#[test]
fn the_task_key_migration_keeps_every_row_and_compacts_events() {
    let db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(include_str!(
        "../../../migrations/routedata/0001_baseline.sql"
    ))
    .unwrap();
    // Migration 2 as its code applies it: columns first, then its script.
    db.execute_batch(
        "ALTER TABLE tasks ADD COLUMN active INTEGER NOT NULL DEFAULT 1; \
         ALTER TABLE itineraries ADD COLUMN rescue_actions TEXT; \
         ALTER TABLE itineraries ADD COLUMN sequence_edits TEXT; \
         ALTER TABLE itineraries ADD COLUMN pause_events TEXT;",
    )
    .unwrap();
    db.execute_batch(include_str!(
        "../../../migrations/routedata/0002_details.sql"
    ))
    .unwrap();
    db.execute_batch(
        "INSERT INTO route_publications VALUES ('p1','job-1','2026-09-25','TST1','area','provider','UTC','final',\
         '2026-09-26T00:00:00Z','2026-09-26T00:10:00Z',1,1,2,1,1,1); \
         INSERT INTO tasks(publication_id,day,itinerary_id,stop_id,task_id,transporter_id,events,active) VALUES \
         ('p1','2026-09-25','itinerary-2','seq-1','task-1','driver-2',\
          '[{\"executionTime\":10,\"taskState\":\"PICKED_UP\",\"taskStateContext\":\"NONE\"},\
            {\"executionTime\":20,\"taskState\":\"DELIVERED\",\"taskStateContext\":\"DELIVERED_TO_DOORSTEP\"}]',1); \
         INSERT INTO addresses VALUES ('a1','1 Example St',NULL,NULL,'Fixture','CA','90000','','',34.0,-118.0,\
         '2026-09-25','2026-09-25');",
    )
    .unwrap();
    db.execute_batch(include_str!(
        "../../../migrations/routedata/0003_task_keys.sql"
    ))
    .unwrap();
    let events: String = db
        .query_row("SELECT events FROM tasks WHERE task_id='task-1'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&events).unwrap(),
        json!([
            [10, "PICKED_UP", "NONE"],
            [20, "DELIVERED", "DELIVERED_TO_DOORSTEP"]
        ])
    );
    // The same task under another itinerary is a row of its own now.
    db.execute(
        "INSERT INTO tasks(publication_id,day,itinerary_id,stop_id,task_id,transporter_id,events,active) \
         VALUES ('p1','2026-09-25','itinerary-1','','task-1','driver-1','[]',0)",
        [],
    )
    .unwrap();
    let rows: i64 = db
        .query_row(
            "SELECT count(*) FROM deliveries WHERE task_id='task-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 2);
    let columns: Vec<String> = db
        .prepare("SELECT name FROM pragma_table_info('addresses')")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(!columns.iter().any(|c| c.starts_with("customer")));
    let kept: String = db
        .query_row(
            "SELECT address1 FROM addresses WHERE address_id='a1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, "1 Example St");
    // An inactive publication's rows are out of the views.
    db.execute("UPDATE route_publications SET active=0", [])
        .unwrap();
    let rows: i64 = db
        .query_row("SELECT count(*) FROM deliveries", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

fn resident(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix(field))
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

// A real day through storage, on a private copy of a DSP's state that already holds one
// publication (DISPATCH_BENCHMARK_STATE, DISPATCH_BENCHMARK_DSP_ID, DISPATCH_BENCHMARK_DAY).
// Opening it migrates it; the day is rebuilt from its stored responses, then stored again
// from them the way a job stores a collection, one step per itinerary, published and
// swept. Prints step times and counts, never a value. Run in release, alone.
#[tokio::test]
#[ignore = "requires a private copy of a DSP's state"]
async fn a_stored_day_goes_through_storage_at_full_size() {
    let root = std::env::var("DISPATCH_BENCHMARK_STATE").expect("DISPATCH_BENCHMARK_STATE");
    let id = std::env::var("DISPATCH_BENCHMARK_DSP_ID").expect("DISPATCH_BENCHMARK_DSP_ID");
    let day = std::env::var("DISPATCH_BENCHMARK_DAY").expect("DISPATCH_BENCHMARK_DAY");
    install();
    let mut config = dispatch_core::foundation::config::Config::load().unwrap();
    config.root = root.into();
    config.environment = Environment::Preview;
    let started = std::time::Instant::now();
    let db = startup::prepare_storage(config).unwrap();
    let opened_ms = started.elapsed().as_millis();
    let state = State::new(db.config.clone()).unwrap();
    let tasks_after_migration = count(&db, &id, "SELECT count(*) FROM tasks");
    let started = std::time::Instant::now();
    let rebuilt = db.reprocess_routes(&id, Some(&day)).unwrap();
    let reprocess_ms = started.elapsed().as_millis();
    let storage = db.routes_db(&id).unwrap();
    let publication = storage
        .one(
            "SELECT id,station,service_area_id,provider,timezone,mode,started_at,collected_at,day \
             FROM route_publications WHERE active=1 AND day=?",
            [&day],
        )
        .unwrap()
        .unwrap();
    // What the stored responses hold, to check the rows against: of the tasks on a route, only a
    // package left undelivered has one.
    let mut raw_kept = 0usize;
    let mut raw_inactive = 0usize;
    let mut raw_delivered = 0i64;
    let pid = s(&publication, "id").to_owned();
    let blob = |name: &str| response(&storage, &pid, name).text().unwrap();
    let names = "SELECT name FROM route_raw WHERE publication_id=? AND name LIKE 'itinerary:%'";
    for (name,) in storage.query_as::<(String,)>(names, [&pid]).unwrap() {
        let value: Value = serde_json::from_str(&blob(&name)).unwrap();
        let details = &value["itineraryDetails"];
        let mut ids = std::collections::HashSet::new();
        for stop in details["stops"].as_array().into_iter().flatten() {
            for task in stop["tasks"].as_array().into_iter().flatten() {
                let new = ids.insert(task["taskId"].as_str().unwrap().to_owned());
                if task["taskType"] == "DROP_OFF" && task["taskState"] == "DELIVERED" {
                    raw_delivered += 1;
                }
                if new && task["taskType"] == "DROP_OFF" && task["taskState"] != "DELIVERED" {
                    raw_kept += 1;
                }
            }
        }
        raw_inactive += details["inactiveTasks"].as_array().map_or(0, |t| {
            t.iter()
                .map(|t| t["taskId"].as_str().unwrap())
                .collect::<std::collections::HashSet<_>>()
                .len()
        });
    }
    let kept = count(
        &db,
        &id,
        &format!("SELECT count(*) FROM tasks WHERE publication_id='{pid}'"),
    );
    let summed = |column: &str| {
        count(
            &db,
            &id,
            &format!("SELECT sum({column}) FROM driver_days WHERE publication_id='{pid}'"),
        )
    };
    assert_eq!(kept as usize, raw_kept);
    assert_eq!(summed("removed") as usize, raw_inactive);
    assert_eq!(summed("delivered"), raw_delivered);
    // The same day stored again from its responses, as a job would store it.
    let jobs = db
        .enqueue_routes(
            &id,
            None,
            &format!("storage-benchmark-{}", std::process::id()),
            Some(&day),
            Mode::Final,
            1,
        )
        .unwrap();
    let job = s(&jobs[0], "id").to_owned();
    let mut capture = routes::fixture(
        &routes::Request::parse(
            &serde_json::from_str::<Value>(&db.job_row(&job, Some(&id)).unwrap().request).unwrap(),
        )
        .unwrap()
        .unwrap(),
    )
    .unwrap();
    // The stored responses, not the fixture's: the lists and every itinerary.
    capture.lists.summaries = serde_json::from_str(&blob("summaries")).unwrap();
    capture.lists.route_summaries = serde_json::from_str(&blob("route_summaries")).unwrap();
    capture.lists.scope.service_area_id = s(&publication, "service_area_id").into();
    capture.lists.scope.provider = s(&publication, "provider").into();
    capture.lists.scope.timezone = s(&publication, "timezone").into();
    capture.itineraries = routes::listed(&capture.lists.summaries, &capture.lists.scope)
        .into_iter()
        .map(|(itinerary, transporter)| routes::ItineraryCapture {
            detail: response(&storage, &pid, &format!("itinerary:{itinerary}")),
            id: itinerary,
            transporter_id: transporter,
        })
        .collect();
    let before = resident("VmRSS:");
    let started = std::time::Instant::now();
    let staged = stage(&state, &db, &id, &job, capture).await.unwrap();
    let stage_ms = started.elapsed().as_millis();
    let staged_publication = s(&staged.data, "publication").to_owned();
    let started = std::time::Instant::now();
    publish_staged(&db, &id, &job, staged).unwrap();
    let publish_ms = started.elapsed().as_millis();
    common::set_job_status(&db, &job, "succeeded").unwrap();
    let mut sweeps = Vec::new();
    loop {
        let started = std::time::Instant::now();
        let more = db.sweep_routes(&id).unwrap();
        sweeps.push(started.elapsed().as_millis());
        if !more {
            break;
        }
    }
    let kept_again = count(
        &db,
        &id,
        &format!("SELECT count(*) FROM tasks WHERE publication_id='{staged_publication}'"),
    );
    assert_eq!(kept_again, kept);
    assert_eq!(
        count(&db, &id, "SELECT count(*) FROM route_publications"),
        1
    );
    let file = std::path::Path::new(&std::env::var("DISPATCH_BENCHMARK_STATE").unwrap())
        .join(format!("dsps/{id}/data/routedata/routedata.sqlite"));
    eprintln!(
        "STORAGE {}",
        json!({
            "openedMs": opened_ms, "tasksAfterMigration": tasks_after_migration,
            "reprocessMs": reprocess_ms, "reprocessed": rebuilt.publications.len(),
            "tasks": kept, "delivered": raw_delivered, "removed": raw_inactive,
            "stageMs": stage_ms,
            "publishMs": publish_ms,
            "sweepSteps": sweeps.len(), "sweepMaxMs": sweeps.iter().max(), "sweepTotalMs": sweeps.iter().sum::<u128>(),
            "rssBeforeStageKB": before, "hwmKB": resident("VmHWM:"),
            "dbBytes": std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0),
        })
    );
}
