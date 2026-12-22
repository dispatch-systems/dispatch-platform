use crate::backend::{
    RoutesStore,
    maintenance::sweep_routes_step,
    saving,
    scope::{day_allowed, default_day},
    shaping::{Shaper, gunzip, gzip, prepare_lists, stamp},
    stage,
    staging::stage_capture,
};
use crate::testing;
use dispatch_core::{
    State,
    db::{Store, s},
    foundation::config::Environment,
    server::startup,
};
use dispatch_cortex::routes::{
    Capture, Collection, Detail, ItineraryCapture, MAX_BODY, MAX_CAPTURE_BYTES, Mode, Request,
    add_capture_bytes,
};
use dispatch_cortex::{
    discovery::CollectionRequest,
    routes::{MAX_ITINERARIES, fixture},
};
use serde_json::json;
use std::sync::Arc;
#[tokio::test]
async fn retained_sweep_selection_rechecks_running_jobs_and_publication_activity() {
    crate::testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    use std::os::unix::fs::PermissionsExt;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    dispatch_core::db::private_dir(root.path()).unwrap();
    let mut config = dispatch_core::foundation::config::Config::load().unwrap();
    config.root = root.path().into();
    config.fixture = true;
    config.development = true;
    config.environment = Environment::Preview;
    let db = startup::prepare_storage(config).unwrap();
    let state = State::new(db.config.clone()).unwrap();
    let bootstrap = dispatch_core::server::operations::bootstrap(
        &db,
        "sweep@example.test",
        "Sweep",
        "Owner",
        "sweep-password-test",
    )
    .unwrap();
    let dsp = s(&bootstrap["dsp"], "id");
    db.set_profile(
        dsp,
        json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
    )
    .unwrap();
    testing::ready_connection(&db, dsp, dispatch_cortex::PROVIDER).unwrap();
    let queued = db
        .enqueue_routes(
            dsp,
            None,
            "sweep-selection",
            Some("2026-09-25"),
            Mode::Final,
            1,
        )
        .unwrap();
    let job = s(&queued[0], "id");
    lease(&db, dsp, job);
    let capture = fixture(&request(Mode::Final)).unwrap();
    let staged = stage(&state, dsp, job, WORKER, capture).await.unwrap();
    testing::set_job_status(&db, job, "failed").unwrap();
    let mut selected = None;
    assert!(sweep_routes_step(&db, dsp, &mut selected).unwrap());
    assert_eq!(selected.as_deref(), Some(staged.publication.as_str()));
    let remaining = || {
        db.routes_db(dsp)
            .unwrap()
            .count("SELECT count(*) FROM stops", [])
            .unwrap()
    };
    let stops = remaining();
    assert!(stops > 0);
    // An intervening job transition must protect even the retained candidate.
    testing::set_job_status(&db, job, "queued").unwrap();
    assert!(!sweep_routes_step(&db, dsp, &mut selected).unwrap());
    assert_eq!(remaining(), stops);
    assert!(selected.is_none());
    testing::set_job_status(&db, job, "failed").unwrap();
    selected = Some(staged.publication.clone());
    db.routes_db(dsp)
        .unwrap()
        .exec(
            "UPDATE route_publications SET active=1 WHERE id=?",
            [&staged.publication],
        )
        .unwrap();
    assert!(!sweep_routes_step(&db, dsp, &mut selected).unwrap());
    assert_eq!(remaining(), stops);
    assert!(selected.is_none());
    db.routes_db(dsp)
        .unwrap()
        .exec(
            "UPDATE route_publications SET active=0 WHERE id=?",
            [&staged.publication],
        )
        .unwrap();
    while sweep_routes_step(&db, dsp, &mut selected).unwrap() {}
    assert!(selected.is_none());
    assert_eq!(
        db.routes_db(dsp)
            .unwrap()
            .count("SELECT count(*) FROM route_publications", [])
            .unwrap(),
        0
    );
}
#[tokio::test]
async fn a_save_still_staging_is_kept_from_the_sweep() {
    testing::install(&[&dispatch_cortex::COLLECTOR], &[&crate::FEATURE]);
    let (_root, db, dsp) = testing::bootstrapped();
    let state = State::new(db.config.clone()).unwrap();
    let asked = request(Mode::Final);
    let capture = fixture(&asked).unwrap();
    // A save's publication is no job's: only its place among the saves staging keeps it.
    let saving = saving::Saving::start(&dsp, "save-1").unwrap();
    stage_capture(&state, &dsp, "save-1", asked, capture, |_| Ok(()))
        .await
        .unwrap();
    assert_eq!(
        saving::Saving::start(&dsp, "save-1").unwrap_err().code,
        "routes_save_running"
    );
    assert!(!sweep_routes_step(&db, &dsp, &mut None).unwrap());
    drop(saving);
    while sweep_routes_step(&db, &dsp, &mut None).unwrap() {}
    let publications = db
        .routes_db(&dsp)
        .unwrap()
        .count("SELECT count(*) FROM route_publications", [])
        .unwrap();
    assert_eq!(publications, 0);
}
/// The worker the tests' jobs are leased to.
const WORKER: &str = "worker";
/// Leases `job`, the DSP's next, to the worker, as the executor does before it stages the job's
/// capture.
fn lease(db: &Store, dsp: &str, job: &str) {
    let leased = db.claim_job(WORKER, |at, _| at == dsp).unwrap();
    assert_eq!(leased.map(|leased| leased.id).as_deref(), Some(job));
}
/// Queues `day`, stages the fixture's day for that job and publishes it, as the executor does.
/// Answers the job's ID.
pub(super) async fn publish(
    state: &Arc<State>,
    db: &Store,
    dsp: &str,
    day: &str,
    mode: Mode,
) -> String {
    publish_edited(state, db, dsp, day, mode, |_| {}).await
}
/// Publishes `day` as `publish` does, the fixture's day as `edit` changes it.
pub(super) async fn publish_edited(
    state: &Arc<State>,
    db: &Store,
    dsp: &str,
    day: &str,
    mode: Mode,
    edit: impl FnOnce(&mut Capture),
) -> String {
    let jobs = db
        .enqueue_routes(dsp, None, day, Some(day), mode, 1)
        .unwrap();
    let job = s(&jobs[0], "id").to_owned();
    let request = serde_json::from_str(&db.job_row(&job, Some(dsp)).unwrap().request).unwrap();
    let mut capture = fixture(&Request::parse(&request).unwrap().unwrap()).unwrap();
    edit(&mut capture);
    lease(db, dsp, &job);
    let staged = stage(state, dsp, &job, WORKER, capture).await.unwrap();
    db.publish_routes(dsp, &job, &staged).unwrap();
    // The executor publishes in the same transaction that finishes the job.
    testing::set_job_status(db, &job, "succeeded").unwrap();
    job
}
/// `read` with another itinerary of `driver`'s, begun an hour after the day's first, whose response
/// shows them on `phone`.
pub(super) fn later(read: &mut Capture, driver: &str, phone: &str) {
    let id = format!("itinerary-{}", read.itineraries.len() + 1);
    let mut summary = read.summaries["itinerarySummaries"][0].clone();
    let began = summary["itineraryStartTime"].as_i64().unwrap() + 3_600_000;
    summary["itineraryId"] = json!(id);
    summary["transporterId"] = json!(driver);
    summary["itineraryStartTime"] = json!(began);
    let summaries = read.summaries["itinerarySummaries"].as_array_mut();
    summaries.unwrap().push(summary);
    let mut response: serde_json::Value =
        serde_json::from_str(&read.itineraries[0].detail.text().unwrap()).unwrap();
    response["itineraryDetails"]["itineraryId"] = json!(id);
    response["itineraryDetails"]["transporterId"] = json!(driver);
    response["transporters"] = json!([{"transporterId":driver,"workPhoneNumber":phone}]);
    read.itineraries.push(ItineraryCapture {
        id,
        transporter_id: driver.into(),
        detail: Detail::of_text(&response.to_string()).unwrap(),
    });
}
pub(super) fn request(mode: Mode) -> Request {
    Request {
        collection: Collection::Routes,
        mode,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Northline Logistics".into(),
        dsp_abbreviation: "NLOG".into(),
        service_area_id: None,
        provider: None,
    }
}
#[test]
fn requests_are_recognized_and_carry_a_scope_once_resolved() {
    assert!(
        Request::parse(&json!({"date":"2026-09-25"}))
            .unwrap()
            .is_none()
    );
    let value = serde_json::to_value(request(Mode::Final)).unwrap();
    assert_eq!(value["collection"], "routes");
    assert_eq!(value["mode"], "final");
    assert!(value.get("serviceAreaId").is_none());
    let parsed = Request::parse(&value).unwrap().unwrap();
    assert!(matches!(
        parsed.scope_request(),
        CollectionRequest::Discover(_)
    ));
    let mut scoped = request(Mode::Snapshot);
    scoped.service_area_id = Some("area-1".into());
    scoped.provider = Some("provider-1".into());
    assert!(matches!(
        scoped.scope_request(),
        CollectionRequest::Scoped(_)
    ));
    let mut half = request(Mode::Final);
    half.provider = Some("provider-1".into());
    assert!(half.validate().is_err());
    assert!(
        Request::parse(&json!({"collection":"routes","date":"2026-09-25","station":"tst1"}))
            .is_err()
    );
}
#[test]
fn days_follow_the_mode() {
    let today = jiff::civil::date(2026, 9, 26);
    assert_eq!(default_day(Mode::Final, today), "2026-09-25");
    assert_eq!(default_day(Mode::Snapshot, today), "2026-09-26");
    assert!(day_allowed(Mode::Final, "2026-09-25", today).is_ok());
    assert!(day_allowed(Mode::Final, "2026-09-26", today).is_err());
    assert!(day_allowed(Mode::Snapshot, "2026-09-26", today).is_ok());
    assert!(day_allowed(Mode::Snapshot, "2026-09-25", today).is_err());
    assert!(day_allowed(Mode::Final, "2026-9-25", today).is_err());
}
#[test]
fn the_fixture_is_a_valid_day_whose_rows_add_up() {
    let capture = fixture(&request(Mode::Final)).unwrap();
    assert_eq!(capture.itineraries.len(), 2);
    let shaped = Shaper::new(&capture)
        .shape(&capture.itineraries[1])
        .unwrap();
    let (stops, tasks, day) = (&shaped.stops, &shaped.tasks, &shaped.day);
    assert_eq!((stops.len(), tasks.len()), (2, 4));
    assert_eq!((day.delivered, day.picked_up, day.not_delivered), (1, 2, 1));
    assert_eq!((day.stops_total, day.stops_completed), (2, 2));
    assert_eq!(tasks[0].tracking_id.as_deref(), Some("TBA000000000001"));
    assert_eq!(stops[0].flags, json!(["dispatchStopFlag"]));
    assert!(day.first_stop_at.unwrap() <= day.last_stop_at.unwrap());
    let inflated = gunzip(&gzip(b"{\"a\":1}").unwrap()).unwrap();
    assert_eq!(inflated, b"{\"a\":1}");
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
fn a_list_too_large_to_read_back_is_refused() {
    let mut capture = fixture(&request(Mode::Final)).unwrap();
    assert!(prepare_lists(&capture).is_ok());
    // Within the day's limit, and over what a read inflates of one response.
    capture.route_summaries = json!([" ".repeat(MAX_BODY)]);
    assert!(capture.validate_response_budget().is_ok());
    let error = prepare_lists(&capture).err().unwrap();
    assert_eq!(error.code, "routes_source_too_large");
}
#[test]
fn stamps_take_seconds_and_milliseconds() {
    assert_eq!(stamp(&json!(1_758_800_000)), Some(1_758_800_000_000));
    assert_eq!(stamp(&json!(1_758_800_000_123i64)), Some(1_758_800_000_123));
    assert_eq!(stamp(&json!(null)), None);
    assert_eq!(stamp(&json!(-5)), None);
}
