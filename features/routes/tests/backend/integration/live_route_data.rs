//! Live route data: today's two lists kept in place, read by read, which hold what the last alone
//! gives, unchanged by historical collections or incomplete reads. Driver Match hears of the drivers
//! a live read names. Made-up days only.
use dispatch_core::{
    State,
    db::{Db, Store},
    manifest::{Feature, Upkeep, events::PeopleChanged, feature, optional},
    testing as common,
};
use dispatch_cortex::{
    self as cortex,
    routes::{self, Capture, Collection, Compressed, ItineraryCapture, Lists, Mode, Request},
};
use dispatch_routes::{LiveKept, RoutesStore, clear_live};
use dispatch_routes_contract::{DayPhones, DriverPhone};
use jiff::ToSpan;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

const P1: &str = "5550100001";
const P2: &str = "5550100002";
const P3: &str = "5550100003";

/// A feature hearing of the people the DSP's data names changing, on for a test's DSP as every
/// feature is, as Driver Match, as Routes tells it.
static HEARING: Feature = Feature {
    switch: optional("hearing", "Hearing", &[]),
    on: &[dispatch_core::on!(PeopleChanged, people_changed)],
    ..feature("hearing")
};
/// Each DSP whose people the stand-in heard changed, once each time.
static CHANGED: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn people_changed(_: Arc<State>, dsp: String, _: PeopleChanged) -> Upkeep {
    let mut heard = CHANGED.lock().unwrap_or_else(|poison| poison.into_inner());
    heard.push(dsp);
    Box::pin(async {})
}
/// How many times the stand-in heard the DSP's people changed.
fn changed(dsp: &str) -> usize {
    let heard = CHANGED.lock().unwrap_or_else(|poison| poison.into_inner());
    heard.iter().filter(|at| *at == dsp).count()
}
/// A DSP with a station and Cortex connected, Routes on, with its server's state.
fn ready() -> (tempfile::TempDir, Store, String, Arc<State>) {
    common::install(
        &[&cortex::COLLECTOR],
        &[&dispatch_routes::FEATURE, &HEARING],
    );
    let (root, db, dsp) = common::bootstrapped();
    db.set_profile(
        &dsp,
        json!({"stationCode":"TST1","abbreviation":"NLOG","setupRequired":false}),
    )
    .unwrap();
    common::ready_connection(&db, &dsp, cortex::PROVIDER).unwrap();
    let state = State::new(db.config.clone()).unwrap();
    (root, db, dsp, state)
}
/// Keeps `lists` as a live reader does, under the DSP's Cortex connection as it stands.
async fn keep_live(state: &Arc<State>, dsp: &str, lists: Lists) -> dispatch_core::Result<LiveKept> {
    let d = dsp.to_owned();
    let revision = state
        .read(move |db| db.connection_revision(&d, cortex::PROVIDER))
        .await?
        .expect("Cortex is connected");
    dispatch_routes::keep_live(state, dsp, lists, revision).await
}
/// Today where the DSP is.
fn today(db: &Store, dsp: &str) -> jiff::civil::Date {
    let zone = dispatch_core::foundation::clock::zone(&db.find_dsp(dsp).unwrap().timezone).unwrap();
    dispatch_core::foundation::clock::today(&zone)
}

/// A made-up day of two drivers, each on a work phone of their own, which a test changes read by
/// read the ways a day changes.
struct Day {
    lists: Lists,
    /// Each itinerary's response, by its id.
    details: BTreeMap<String, Value>,
}
impl Day {
    fn new(day: &str) -> Self {
        let request = Request::parse(&json!({"collection":"routes","mode":"snapshot","date":day,
            "station":"TST1","timezone":"UTC","dspName":"Test Owner","dspAbbreviation":"NLOG"}))
        .unwrap()
        .unwrap();
        let read = routes::fixture(&request).unwrap();
        let details = read.itineraries.into_iter().map(|itinerary| {
            let response = itinerary.detail.text().unwrap();
            (itinerary.id, serde_json::from_str(&response).unwrap())
        });
        let mut day = Self {
            details: details.collect(),
            lists: read.lists,
        };
        for (n, phone) in [P1, P2].into_iter().enumerate() {
            day.phone(n, phone);
        }
        day
    }
    /// The `n`th driver's work phone, as every list and their itinerary show it.
    fn phone(&mut self, n: usize, phone: &str) {
        self.lists.summaries["transporters"][n]["workPhoneNumber"] = json!(phone);
        self.lists.route_summaries["transporters"][n]["workPhoneNumber"] = json!(phone);
        let itinerary = format!("itinerary-{}", n + 1);
        self.details.get_mut(&itinerary).unwrap()["transporters"][0]["workPhoneNumber"] =
            json!(phone);
    }
    /// Its lists as a read finished `after` milliseconds past the first started.
    fn lists(&self, after: i64) -> Lists {
        let at = self.lists.started_at + after;
        Lists {
            started_at: at,
            finished_at: at,
            ..self.lists.clone()
        }
    }
    /// The day as that read collects it: its lists, and every itinerary they name.
    fn read(&self, after: i64) -> Capture {
        let lists = self.lists(after);
        let itineraries = routes::listed(&lists.summaries, &lists.scope).into_iter();
        Capture {
            version: 1,
            collection: Collection::Routes,
            mode: Mode::Snapshot,
            itineraries: itineraries
                .map(|(id, transporter_id)| ItineraryCapture {
                    detail: Compressed::of_text(&self.details[&id].to_string()).unwrap(),
                    id,
                    transporter_id,
                })
                .collect(),
            lists,
        }
    }
}

/// Live route data's tables, as Routes declares them.
fn live_tables() -> &'static [&'static str] {
    let mut tables = dispatch_routes::FEATURE.tables.iter();
    tables.find(|(of, _)| *of == "routelive").unwrap().1
}
/// The rows `live` holds, by table, without the IDs its read is given: that read's, and every
/// address and driver.
fn held(live: &Db) -> BTreeMap<&'static str, Vec<Value>> {
    let rows = |table: &str| {
        let sql = match table {
            "route_publications" => format!("SELECT * FROM {table} WHERE active=1"),
            "addresses" | "drivers" => format!("SELECT * FROM {table}"),
            _ => format!(
                "SELECT t.* FROM {table} t JOIN route_publications p \
                 ON p.id=t.publication_id AND p.active=1"
            ),
        };
        let mut rows = live.all(&sql, []).unwrap();
        for row in &mut rows {
            for id in ["id", "job_id", "publication_id"] {
                row.as_object_mut().unwrap().remove(id);
            }
        }
        rows.sort_by_cached_key(Value::to_string);
        rows
    };
    live_tables()
        .iter()
        .map(|table| (*table, rows(table)))
        .collect()
}
/// Runs the DSP's next queued collection as its executor does, bringing it `read`.
async fn run(state: &Arc<State>, dsp: &str, read: Capture) -> dispatch_core::Result<String> {
    common::run_job(state, dsp, serde_json::to_value(read)?).await
}
/// Collects `read` under a key of its own, as the standard collection does.
async fn collect(
    state: &Arc<State>,
    db: &Store,
    dsp: &str,
    read: Capture,
) -> dispatch_core::Result<String> {
    let (key, day) = (
        format!("read-{}", read.lists.finished_at),
        &read.lists.scope.date,
    );
    db.enqueue_routes(dsp, None, &key, Some(day), read.mode, 1)?;
    run(state, dsp, read).await
}
/// The day live route data holds, as other features read it.
fn live_day(db: &Store, dsp: &str) -> Option<String> {
    let live = dispatch_routes_contract::live_for_dsp(db, dsp).unwrap();
    live.expect("Routes is on").live_day(db, dsp).unwrap()
}
/// Each driver's latest work phone of the live day, as other features read them.
fn live_phones(db: &Store, dsp: &str) -> DayPhones {
    let live = dispatch_routes_contract::live_for_dsp(db, dsp).unwrap();
    live.expect("Routes is on")
        .day_phones(db, dsp, &today(db, dsp).to_string())
        .unwrap()
}
/// Each driver's latest work phone historical route data keeps of `day`, as other features read
/// them.
fn saved_phones(db: &Store, dsp: &str, day: &str) -> DayPhones {
    let routes = dispatch_routes_contract::for_dsp(db, dsp).unwrap();
    routes
        .expect("Routes is on")
        .day_phones(db, dsp, day)
        .unwrap()
}
/// `driver`'s own latest work phone of a day, no other driver's.
fn latest(driver: &str, phone: &str) -> DriverPhone {
    DriverPhone {
        driver_id: driver.into(),
        phone: phone.into(),
        shared: false,
    }
}

/// An unfinished live publication's metadata and itinerary, without any shared names. Fixture
/// setup only: the current product still writes one live read in place.
fn inactive_live_read(live: &Db) {
    live.transaction(|| {
        live.exec(
            "INSERT INTO route_publications(id,job_id,day,station,service_area_id,provider,\
             timezone,mode,started_at,collected_at,active,route_count,itinerary_count,\
             stop_count,task_count,adapter_version) \
             SELECT 'inactive-live','inactive-job',day,station,service_area_id,provider,\
             timezone,mode,started_at,'9999-01-01T00:00:00Z',0,0,1,0,0,adapter_version \
             FROM route_publications WHERE active=1",
            [],
        )?;
        live.exec(
            "INSERT INTO itineraries(publication_id,day,itinerary_id,transporter_id,driver_name,\
             breaks,planned_breaks,summary,work_phone) \
             SELECT id,day,'unpublished-itinerary','unpublished-driver','Unpublished Driver',\
             '[]','[]','{}','5550100003' FROM route_publications WHERE id='inactive-live'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
}

#[tokio::test]
async fn inactive_live_rows_do_not_make_a_planned_read_look_lost() {
    let (_root, db, dsp, state) = ready();
    let mut day = Day::new(&today(&db, &dsp).to_string());
    day.lists.summaries["itinerarySummaries"] = json!([]);
    keep_live(&state, &dsp, day.lists(0)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    let publication = live
        .one("SELECT id FROM route_publications WHERE active=1", [])
        .unwrap()
        .unwrap();
    inactive_live_read(&live);
    for after in [1, 2] {
        let kept = keep_live(&state, &dsp, day.lists(after)).await.unwrap();
        assert_eq!((kept.listed, kept.changed), (0, 0));
    }
    assert_eq!(
        live.one("SELECT id FROM route_publications WHERE active=1", [])
            .unwrap(),
        Some(publication)
    );
    assert_eq!(
        live.count("SELECT count(*) FROM itineraries", []).unwrap(),
        1
    );
    assert_eq!(live_phones(&db, &dsp), DayPhones::Read(Vec::new()));
    let historical = dispatch_routes_contract::for_dsp(&db, &dsp)
        .unwrap()
        .unwrap();
    assert!(!historical.ever_work_phone(&db, &dsp, P3).unwrap());

    // A driver seen only on an earlier route assignment is still someone in this live day.
    for list in ["rmsRouteSummaries", "transporters"] {
        let assigned = &mut day.lists.route_summaries[list];
        assigned.as_array_mut().unwrap().pop();
    }
    keep_live(&state, &dsp, day.lists(3)).await.unwrap();
    let people = dispatch_routes::FEATURE
        .people
        .iter()
        .find(|people| people.kind.id == "routes_live")
        .unwrap();
    let mut named: Vec<_> = (people.read)(&db, &dsp)
        .unwrap()
        .into_iter()
        .map(|person| (person.id, person.name))
        .collect();
    named.sort();
    assert_eq!(
        named,
        [
            ("driver-1".into(), "Fixture Driver".into()),
            ("driver-2".into(), "Second Driver".into()),
        ]
    );
    let (_, records) = people.records.unwrap();
    assert!(records(&db, &dsp).unwrap().is_empty());

    // Starting again without a current publication uses the existing full live reset.
    live.exec("UPDATE route_publications SET active=0 WHERE active=1", [])
        .unwrap();
    keep_live(&state, &dsp, day.lists(4)).await.unwrap();
    assert_eq!(
        live.count("SELECT count(*) FROM route_publications", [])
            .unwrap(),
        1
    );
    let named = (people.read)(&db, &dsp).unwrap();
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].id, "driver-1");
}

#[tokio::test]
async fn ambiguous_live_publications_are_refused_before_a_read_is_written() {
    let (_root, db, dsp, state) = ready();
    let day = Day::new(&today(&db, &dsp).to_string());
    keep_live(&state, &dsp, day.lists(0)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    inactive_live_read(&live);
    live.exec(
        "UPDATE route_publications SET service_area_id=service_area_id||'-other',active=1 \
         WHERE id='inactive-live'",
        [],
    )
    .unwrap();
    let before = held(&live);
    let refused = keep_live(&state, &dsp, day.lists(1)).await.unwrap_err();
    assert_eq!(refused.code, "routes_capture_invalid");
    assert_eq!(held(&live), before);
}

#[tokio::test]
async fn a_live_day_kept_in_place_holds_what_its_last_read_alone_gives() {
    let (_root, db, dsp, state) = ready();
    let mut day = Day::new(&today(&db, &dsp).to_string());
    let listed = day.lists.summaries["itinerarySummaries"].clone();
    let live = db.routes_live_db(&dsp).unwrap();
    // Another DSP's, emptied before each read, holds that read alone.
    let (_other_root, other_db, other, other_state) = ready();
    let alone = other_db.routes_live_db(&other).unwrap();
    let mut reads = Vec::new();

    // Routes planned and drivers assigned, nobody dispatched yet: whole, its drivers named.
    day.lists.summaries["itinerarySummaries"] = json!([]);
    reads.push(("planned", 0, day.lists(0)));
    // Dispatched: each on a phone of their own.
    day.lists.summaries["itinerarySummaries"] = listed.clone();
    reads.push(("dispatched", 2, day.lists(1)));
    // One itinerary gone from the list, and the other further along.
    day.lists.summaries["itinerarySummaries"] = json!([listed[0]]);
    let first = &mut day.lists.summaries["itinerarySummaries"][0];
    first["stopProgress"] = json!({"completed":1,"total":3});
    first["packageSummary"] = json!({"DELIVERED":1,"REMAINING":4,"UNDELIVERABLE":0});
    first["totalPackages"] = json!(5);
    first["breaks"][0]["state"] = json!("ON");
    reads.push(("narrowed", 1, day.lists(2)));
    // Both back, the first without its breaks, on another phone; the second's route off the list.
    day.lists.summaries["itinerarySummaries"] = listed;
    let first = &mut day.lists.summaries["itinerarySummaries"][0];
    first["breaks"] = json!([]);
    first["plannedBreaks"] = json!([]);
    let routes = &mut day.lists.route_summaries["rmsRouteSummaries"];
    routes.as_array_mut().unwrap().pop();
    day.phone(0, P3);
    reads.push(("changed", 2, day.lists(3)));

    for (what, itineraries, read) in reads {
        let kept = keep_live(&state, &dsp, read.clone()).await.unwrap();
        assert_eq!(kept.listed, itineraries, "{what}");
        clear_live(&other_state, &other).await.unwrap();
        keep_live(&other_state, &other, read).await.unwrap();
        let (mut kept, mut alone) = (held(&live), held(&alone));
        // A driver off the list keeps what a read before sent of them.
        kept.remove("drivers");
        alone.remove("drivers");
        assert_eq!(kept, alone, "{what}");
    }
    assert_eq!(held(&live), held(&alone), "both drivers listed again");

    // Read again unchanged, nothing is written.
    let before = held(&live);
    let again = keep_live(&state, &dsp, day.lists(4)).await.unwrap();
    assert_eq!((again.listed, again.changed), (2, 0));
    assert_eq!(held(&live)["itineraries"], before["itineraries"]);
    // Each driver's latest phone is the one its last read shows.
    let phones = DayPhones::Read(vec![latest("driver-1", P3), latest("driver-2", P2)]);
    assert_eq!(live_phones(&db, &dsp), phones);
}

#[tokio::test]
async fn a_read_that_isnt_whole_or_isnt_of_today_changes_nothing() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    // Before the day's first itinerary, a list naming none is whole; one without its list of
    // itineraries, or of routes, is not.
    let named_none = |after| {
        let mut read = day.lists(after);
        read.summaries["itinerarySummaries"] = json!([]);
        read
    };
    keep_live(&state, &dsp, named_none(0)).await.unwrap();
    let mut unlisted = [day.lists(1), day.lists(1)];
    let [itineraries, routes] = &mut unlisted;
    itineraries.summaries["itinerarySummaries"] = json!(null);
    routes.route_summaries["rmsRouteSummaries"] = json!(null);
    for read in unlisted {
        let refused = keep_live(&state, &dsp, read).await.unwrap_err();
        assert_eq!(refused.code, "routes_capture_invalid");
    }
    keep_live(&state, &dsp, day.lists(1)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    let before = held(&live);

    let yesterday = Day::new(&(today - 1.days()).to_string()).lists(2);
    let mut elsewhere = day.lists(2);
    elsewhere.scope.station = "TST2".into();
    // East of the DSP's UTC, where its day has always begun, so only the scope refuses it.
    let mut zoned = day.lists(2);
    zoned.scope.timezone = "Asia/Tokyo".into();
    for (read, code, why) in [
        (
            named_none(2),
            "routes_capture_invalid",
            "a list naming none once dispatched",
        ),
        (yesterday, "routes_day_not_available", "another day"),
        (elsewhere, "routes_scope_mismatch", "another station"),
        (
            zoned,
            "routes_scope_mismatch",
            "another scope than the station's",
        ),
    ] {
        let refused = keep_live(&state, &dsp, read).await.unwrap_err();
        assert_eq!(refused.code, code, "{why}");
    }
    // One read under a revision of the Cortex connection it no longer has, as once its
    // credentials were replaced, is no longer the DSP's to keep.
    let revision = db
        .connection_revision(&dsp, cortex::PROVIDER)
        .unwrap()
        .unwrap();
    common::change_connection(&db, &dsp, cortex::PROVIDER).unwrap();
    let stale = dispatch_routes::keep_live(&state, &dsp, day.lists(3), revision);
    assert_eq!(stale.await.unwrap_err().code, "connection_changed");
    assert_eq!(held(&live), before);
    // One collected no later than the read kept is no read of today since.
    let earlier = keep_live(&state, &dsp, day.lists(0)).await.unwrap();
    assert_eq!(earlier.changed, 0);
    assert_eq!(held(&live), before);

    let owner = common::a_user(&db);
    db.set_feature(&dsp, "routes", false, &owner).unwrap();
    let refused = keep_live(&state, &dsp, day.lists(3)).await.unwrap_err();
    assert_eq!(refused.code, "routes_off");
    assert_eq!(
        clear_live(&state, &dsp).await.unwrap_err().code,
        "routes_off"
    );
    assert_eq!(held(&live), before);
}

/// Leaves `live` a route's own response, as a release before this one kept every route's.
fn kept_before(live: &Db) {
    live.exec(
        "INSERT INTO route_raw(publication_id,name,encoding,raw_bytes,body) \
         SELECT id,'itinerary:itinerary-1','gzip',1,zeroblob(65536) FROM route_publications",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn clearing_empties_live_route_data_and_gives_its_space_back() {
    let (_root, db, dsp, state) = ready();
    let day = Day::new(&today(&db, &dsp).to_string());
    keep_live(&state, &dsp, day.lists(1)).await.unwrap();
    kept_before(&db.routes_live_db(&dsp).unwrap());
    let pages = |db: &Store| {
        let live = db.routes_live_db(&dsp).unwrap();
        live.count("SELECT page_count FROM pragma_page_count()", [])
            .unwrap()
    };
    inactive_live_read(&db.routes_live_db(&dsp).unwrap());
    let full = pages(&db);
    clear_live(&state, &dsp).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    for table in live_tables() {
        let held = live
            .count(&format!("SELECT count(*) FROM {table}"), [])
            .unwrap();
        assert_eq!(held, 0, "{table}");
    }
    drop(live);
    assert!(pages(&db) < full, "{} of {full} pages", pages(&db));
    assert_eq!(live_day(&db, &dsp), None);
}

#[tokio::test]
async fn the_addresses_a_release_before_kept_of_the_live_day_are_emptied() {
    let (_root, db, dsp, _state) = ready();
    let live = db.routes_live_db(&dsp).unwrap();
    let address = "INSERT INTO addresses(address_id,first_seen_day,last_seen_day) \
        VALUES ('address-1','2026-09-25','2026-09-25')";
    live.exec(address, []).unwrap();
    live.0
        .execute_batch(include_str!(
            "../../../migrations/routelive/0005_unread_addresses.sql"
        ))
        .unwrap();
    assert_eq!(live.count("SELECT count(*) FROM addresses", []).unwrap(), 0);
}

#[tokio::test]
async fn historical_jobs_including_a_legacy_stop_never_replace_or_empty_the_live_read() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp).to_string();
    let mut day = Day::new(&today);
    keep_live(&state, &dsp, day.lists(1)).await.unwrap();
    let before = held(&db.routes_live_db(&dsp).unwrap());

    // An independent collection sees a different assignment.
    day.phone(0, P3);
    collect(&state, &db, &dsp, day.read(2)).await.unwrap();
    assert_eq!(held(&db.routes_live_db(&dsp).unwrap()), before);
    let saved = || saved_phones(&db, &dsp, &today);
    let driven = |phone| DayPhones::Read(vec![latest("driver-1", phone), latest("driver-2", P2)]);
    assert_eq!(saved(), driven(P3));

    // A job already queued before upgrade can finish like any other historical read.
    let key = format!("routes:live:{today}");
    db.enqueue_routes(&dsp, None, &key, Some(&today), Mode::Snapshot, 1)
        .unwrap();
    day.phone(0, P1);
    run(&state, &dsp, day.read(3)).await.unwrap();
    assert_eq!(saved(), driven(P1));
    assert_eq!(held(&db.routes_live_db(&dsp).unwrap()), before);
    assert_eq!(live_day(&db, &dsp), Some(today));
    assert!(
        db.active_job_ids(&dsp, routes::JOB_KIND)
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn a_read_naming_no_itinerary_is_refused_for_a_day_that_has_one() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    let lost = |after| {
        let mut read = day.read(after);
        read.lists.summaries["itinerarySummaries"] = json!([]);
        read.itineraries.clear();
        read
    };
    let own = DayPhones::Read(vec![latest("driver-1", P1), latest("driver-2", P2)]);
    // Live route data alone already has some.
    keep_live(&state, &dsp, day.lists(0)).await.unwrap();
    let refused = collect(&state, &db, &dsp, lost(1)).await.unwrap_err();
    assert_eq!(refused.code, "routes_capture_invalid");
    let saved = || saved_phones(&db, &dsp, &today.to_string());
    assert_eq!(
        (live_phones(&db, &dsp), saved()),
        (own.clone(), DayPhones::Uncollected)
    );

    // The day's read has some, which stays the day's.
    common::set_every_status(&db, "failed").unwrap();
    collect(&state, &db, &dsp, day.read(2)).await.unwrap();
    clear_live(&state, &dsp).await.unwrap();
    let refused = collect(&state, &db, &dsp, lost(3)).await.unwrap_err();
    assert_eq!(refused.code, "routes_capture_invalid");
    assert_eq!(saved(), own);
}
#[tokio::test]
async fn driver_match_hears_of_each_driver_live_route_data_names_first() {
    let (_root, db, dsp, state) = ready();
    let mut day = Day::new(&today(&db, &dsp).to_string());
    let lists = &mut day.lists;
    let listed = lists.summaries["itinerarySummaries"].clone();
    lists.summaries["itinerarySummaries"] = json!([listed[0]]);
    lists.route_summaries["transporters"] = json!([lists.route_summaries["transporters"][0]]);
    keep_live(&state, &dsp, day.lists(1)).await.unwrap();
    assert_eq!(changed(&dsp), 1);
    keep_live(&state, &dsp, day.lists(2)).await.unwrap();
    assert_eq!(changed(&dsp), 1);
    day.lists.summaries["itinerarySummaries"] = listed;
    keep_live(&state, &dsp, day.lists(3)).await.unwrap();
    assert_eq!(changed(&dsp), 2);
}
