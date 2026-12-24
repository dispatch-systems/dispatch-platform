//! Live route data: today's whole reads kept in place, read by read, which must read as each read
//! staged whole into historical route data does, each driver's latest work phone too; what a read
//! that isn't whole changes, which is nothing; the day saved into historical route data and live
//! route data emptied; and Driver Match told of the drivers it names. Made-up days only.
use dispatch_core::{
    Changes, State,
    db::{Db, Store, s},
    manifest::{Feature, Upkeep, events::PeopleChanged, feature, optional},
    testing as common,
};
use dispatch_cortex::{
    self as cortex,
    routes::{self, Capture, Mode, Request},
};
use dispatch_routes::{LiveKept, RoutesStore, clear_live, save_and_clear_live, save_live_day};
use dispatch_routes_contract::{DayPhones, DriverPhone};
use jiff::ToSpan;
use rusqlite::types::Value as SqlValue;
use serde_json::{Map, Value, json};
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
/// Keeps `read` as a live reader does, under the DSP's Cortex connection as it stands.
async fn keep_live(
    state: &Arc<State>,
    dsp: &str,
    read: Capture,
) -> dispatch_core::Result<LiveKept> {
    let d = dsp.to_owned();
    let revision = state
        .read(move |db| db.connection_revision(&d, cortex::PROVIDER))
        .await?
        .expect("Cortex is connected");
    dispatch_routes::keep_live(state, dsp, read, revision).await
}
/// Today where the DSP is.
fn today(db: &Store, dsp: &str) -> jiff::civil::Date {
    let zone = dispatch_core::foundation::clock::zone(&db.find_dsp(dsp).unwrap().timezone).unwrap();
    dispatch_core::foundation::clock::today(&zone)
}

/// A made-up day of two drivers, each on a work phone of their own, which a test changes read by
/// read the ways a day changes.
struct Day {
    summaries: Value,
    route_summaries: Value,
    /// Each itinerary's response, by its id.
    details: BTreeMap<String, Value>,
    lists: Capture,
}
impl Day {
    fn new(day: &str) -> Self {
        let request = Request::parse(&json!({"collection":"routes","mode":"snapshot","date":day,
            "station":"TST1","timezone":"UTC","dspName":"Test Owner","dspAbbreviation":"NLOG"}))
        .unwrap()
        .unwrap();
        let mut lists = routes::fixture(&request).unwrap();
        let details = std::mem::take(&mut lists.itineraries)
            .into_iter()
            .map(|i| {
                (
                    i.id,
                    serde_json::from_str(&i.detail.text().unwrap()).unwrap(),
                )
            })
            .collect();
        let mut day = Self {
            summaries: lists.summaries.clone(),
            route_summaries: lists.route_summaries.clone(),
            details,
            lists,
        };
        for (n, phone) in [P1, P2].into_iter().enumerate() {
            day.phone(n, phone);
        }
        day
    }
    /// The `n`th driver's work phone, as every list and their itinerary show it.
    fn phone(&mut self, n: usize, phone: &str) {
        self.summaries["transporters"][n]["workPhoneNumber"] = json!(phone);
        self.route_summaries["transporters"][n]["workPhoneNumber"] = json!(phone);
        let itinerary = format!("itinerary-{}", n + 1);
        self.details.get_mut(&itinerary).unwrap()["transporters"][0]["workPhoneNumber"] =
            json!(phone);
    }
    /// The `id` itinerary's detail.
    fn detail(&mut self, id: &str) -> &mut Value {
        &mut self.details.get_mut(id).unwrap()["itineraryDetails"]
    }
    /// The day as a whole read finished `after` milliseconds past the first started: its lists,
    /// and every itinerary its list names.
    fn read(&self, after: i64) -> Capture {
        let mut capture = Capture {
            summaries: self.summaries.clone(),
            route_summaries: self.route_summaries.clone(),
            started_at: self.lists.started_at + after,
            finished_at: self.lists.started_at + after,
            ..self.lists.clone()
        };
        capture.itineraries = routes::listed(&capture.summaries, &capture.scope)
            .into_iter()
            .map(|(id, transporter_id)| routes::ItineraryCapture {
                detail: dispatch_cortex::routes::Detail::of_text(&self.details[&id].to_string())
                    .unwrap(),
                id,
                transporter_id,
            })
            .collect();
        capture
    }
}

/// The tables both route data keep, as Routes declares them.
fn shared_tables() -> Vec<&'static str> {
    let tables = |storage: &str| {
        let mut tables = dispatch_routes::FEATURE.tables.iter();
        tables.find(|(of, _)| *of == storage).unwrap().1
    };
    let live = tables("routelive");
    tables("routedata")
        .iter()
        .copied()
        .filter(|table| live.contains(table))
        .collect()
}
/// A table's rows as its readers read them, without the ids each publication is given: the
/// active publication's, or every row of one the days share; responses inflated.
fn rows(db: &Db, table: &str) -> Vec<Map<String, Value>> {
    let columns = db
        .all(
            &format!("SELECT name FROM pragma_table_info('{table}')"),
            [],
        )
        .unwrap();
    let has = |column: &str| columns.iter().any(|c| s(c, "name") == column);
    let sql = if table == "route_publications" {
        "SELECT * FROM route_publications WHERE active=1 ORDER BY day".to_owned()
    } else if has("publication_id") {
        format!(
            "SELECT t.* FROM {table} t JOIN route_publications p ON p.id=t.publication_id \
             AND p.active=1 ORDER BY 2,3,4"
        )
    } else {
        format!("SELECT * FROM {table} ORDER BY 1,2,3")
    };
    let mut rows = Vec::new();
    for row in db.all(&sql, []).unwrap() {
        let Value::Object(mut row) = row else {
            unreachable!("a row is an object")
        };
        row.remove("publication_id");
        if table == "route_publications" {
            row.remove("id");
            // Only historical route data stores a day without some task rows, marked so.
            row.remove("tasks_pruned");
        }
        if table == "route_raw" {
            let body: Vec<u8> =
                db.0.query_row(
                    "SELECT r.body FROM route_raw r JOIN route_publications p \
                     ON p.id=r.publication_id AND p.active=1 WHERE r.name=?",
                    [s(&Value::Object(row.clone()), "name")],
                    |r| r.get(0),
                )
                .unwrap();
            row.insert(
                "body".into(),
                json!(String::from_utf8(dispatch_routes::gunzip(&body).unwrap()).unwrap()),
            );
        }
        rows.push(row);
    }
    rows
}
/// The rows the live day retains, by table.
fn held(db: &Db) -> Vec<Vec<Map<String, Value>>> {
    shared_tables()
        .into_iter()
        .map(|table| rows(db, table))
        .collect()
}

/// How live route data reads otherwise than historical route data, table by table, once the day
/// saved from it is the day's read there: none. Historical route data names the drivers whose
/// itineraries it holds; live route data also those only assigned to a route yet. And a saved
/// day has no row for a task its driver delivered or picked up, which live route data has.
fn differences(db: &Store, dsp: &str) -> Vec<String> {
    while db.sweep_routes(dsp).unwrap() {}
    let (live, historical) = (db.routes_live_db(dsp).unwrap(), db.routes_db(dsp).unwrap());
    let mut found = Vec::new();
    for table in shared_tables() {
        let (mut kept, saved) = (rows(&live, table), rows(&historical, table));
        if table == "drivers" {
            let assigned: Vec<Value> = live
                .all(
                    "SELECT DISTINCT a.value id FROM routes r, json_each(r.transporter_ids) a \
                     WHERE a.value NOT IN (SELECT transporter_id FROM itineraries)",
                    [],
                )
                .unwrap();
            let saved_ids: Vec<&Value> = saved.iter().map(|row| &row["transporter_id"]).collect();
            kept.retain(|row| {
                saved_ids.contains(&&row["transporter_id"])
                    || !assigned.iter().any(|a| a["id"] == row["transporter_id"])
            });
        }
        if table == "tasks" {
            kept.retain(|row| {
                row["active"] == 0
                    || (row["task_type"] != "PICK_UP" && row["task_state"] != "DELIVERED")
            });
        }
        if kept != saved {
            found.push(format!(
                "{table}: {} kept, {} saved",
                kept.len(),
                saved.len()
            ));
        }
    }
    found
}
/// Keeps `read` live, then saves the day live route data holds into historical route data.
async fn keep_and_save(state: &Arc<State>, dsp: &str, read: Capture) -> LiveKept {
    let kept = keep_live(state, dsp, read).await.unwrap();
    assert_eq!(save_live_day(state, dsp).await.unwrap(), Some(true));
    kept
}
/// Each driver's latest work phone of the live day, as other features read them.
fn live_phones(db: &Store, dsp: &str) -> DayPhones {
    let live = dispatch_routes_contract::live_for_dsp(db, dsp).unwrap();
    live.expect("Routes is on").day_phones(db, dsp).unwrap()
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

/// An unfinished live publication's metadata and itinerary, without its raw responses or any
/// shared names. Fixture setup only: the current product still writes one live read in place.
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
    day.summaries["itinerarySummaries"] = json!([]);
    keep_live(&state, &dsp, day.read(0)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    let publication = live
        .one("SELECT id FROM route_publications WHERE active=1", [])
        .unwrap()
        .unwrap();
    inactive_live_read(&live);
    for after in [1, 2] {
        let kept = keep_live(&state, &dsp, day.read(after)).await.unwrap();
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
    day.route_summaries["rmsRouteSummaries"]
        .as_array_mut()
        .unwrap()
        .pop();
    day.route_summaries["transporters"]
        .as_array_mut()
        .unwrap()
        .pop();
    keep_live(&state, &dsp, day.read(3)).await.unwrap();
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
    keep_live(&state, &dsp, day.read(4)).await.unwrap();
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
    keep_live(&state, &dsp, day.read(0)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    inactive_live_read(&live);
    live.exec(
        "UPDATE route_publications SET service_area_id=service_area_id||'-other',active=1 \
         WHERE id='inactive-live'",
        [],
    )
    .unwrap();
    let before = held(&live);
    let refused = keep_live(&state, &dsp, day.read(1)).await.unwrap_err();
    assert_eq!(refused.code, "routes_capture_invalid");
    assert_eq!(held(&live), before);
}

#[tokio::test]
async fn a_live_day_kept_in_place_reads_as_each_read_saved_whole() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let mut day = Day::new(&today.to_string());
    let listed = day.summaries["itinerarySummaries"].clone();

    // Routes planned and drivers assigned, nobody dispatched yet: whole, its drivers named.
    day.summaries["itinerarySummaries"] = json!([]);
    let planned = keep_and_save(&state, &dsp, day.read(0)).await;
    assert_eq!(planned.listed, 0);
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "planned");
    let live = db.routes_live_db(&dsp).unwrap();
    assert_eq!(live.count("SELECT count(*) FROM drivers", []).unwrap(), 2);

    // Dispatched: each on a phone of their own.
    day.summaries["itinerarySummaries"] = listed.clone();
    let dispatched = keep_and_save(&state, &dsp, day.read(1)).await;
    assert_eq!(dispatched.listed, 2);
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "dispatched");

    // One itinerary gone from the list; a task gone and another changed, an unknown stop gone.
    day.summaries["itinerarySummaries"] = json!([listed[0]]);
    let first = day.detail("itinerary-1");
    first["stops"][1]["tasks"].as_array_mut().unwrap().pop();
    first["stops"][1]["tasks"][0]["taskState"] = json!("UNDELIVERABLE");
    first["unknownStops"] = json!([]);
    let narrowed = keep_and_save(&state, &dsp, day.read(2)).await;
    assert_eq!(narrowed.listed, 1);
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "narrowed");

    // Both back, the first without its breaks or its first stop; the second route off the list,
    // an address moved, the first driver's record on another phone.
    day.summaries["itinerarySummaries"] = listed.clone();
    day.summaries["itinerarySummaries"][0]["breaks"] = json!([]);
    day.detail("itinerary-1")["stops"]
        .as_array_mut()
        .unwrap()
        .remove(0);
    (day.route_summaries["rmsRouteSummaries"]
        .as_array_mut()
        .unwrap())
    .pop();
    for detail in day.details.values_mut() {
        detail["addresses"][0]["address1"] = json!("9 Moved St");
    }
    day.phone(0, P3);
    keep_and_save(&state, &dsp, day.read(3)).await;
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "changed");

    // Read again unchanged, nothing is written: each driver's latest phone of the day, live and as
    // saved, and none of another day.
    let again = keep_and_save(&state, &dsp, day.read(4)).await;
    assert_eq!((again.listed, again.changed), (2, 0));
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "unchanged");
    let phones = DayPhones::Read(vec![latest("driver-1", P3), latest("driver-2", P2)]);
    assert_eq!(live_phones(&db, &dsp), phones);
    assert_eq!(saved_phones(&db, &dsp, &today.to_string()), phones);
    let yesterday = (today - 1.days()).to_string();
    assert_eq!(saved_phones(&db, &dsp, &yesterday), DayPhones::Uncollected);
}

#[tokio::test]
async fn a_day_stored_with_every_task_row_reads_as_one_stored_without() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp).to_string();
    keep_and_save(&state, &dsp, Day::new(&today).read(0)).await;
    let read = || {
        (
            db.route_itinerary(&dsp, &today, "itinerary-1").unwrap(),
            db.route_itinerary(&dsp, &today, "itinerary-2").unwrap(),
            db.route_package(&dsp, "TBA000000000001").unwrap(),
            db.route_package(&dsp, "TBA000000000002").unwrap(),
            db.route_package(&dsp, "TBA000000000009").unwrap(),
        )
    };
    let without = read();
    assert_eq!(without.2.events.len(), 4);

    // The day as a release before stored it: a row for every task, which live route data has
    // of it, unmarked and naming no package.
    let (live, saved) = (
        db.routes_live_db(&dsp).unwrap(),
        db.routes_db(&dsp).unwrap(),
    );
    let publication = saved
        .one("SELECT id FROM route_publications WHERE active=1", [])
        .unwrap()
        .unwrap();
    let mut whole = live.0.prepare("SELECT * FROM tasks").unwrap();
    let columns: Vec<String> = whole.column_names().map(Into::into).collect();
    let publication_at = columns.iter().position(|c| c == "publication_id");
    let insert = format!(
        "INSERT OR IGNORE INTO tasks ({}) VALUES ({})",
        columns.join(","),
        vec!["?"; columns.len()].join(",")
    );
    let mut tasks = whole.query([]).unwrap();
    let mut added = 0;
    while let Some(task) = tasks.next().unwrap() {
        let mut task: Vec<SqlValue> = (0..columns.len())
            .map(|column| task.get(column).unwrap())
            .collect();
        task[publication_at.unwrap()] = SqlValue::Text(s(&publication, "id").into());
        added += saved
            .0
            .execute(&insert, rusqlite::params_from_iter(task))
            .unwrap();
    }
    assert_eq!(added, 7);
    saved.exec("DELETE FROM package_days", []).unwrap();
    saved
        .exec("UPDATE route_publications SET tasks_pruned=0", [])
        .unwrap();
    assert_eq!(read(), without);
}

#[tokio::test]
async fn a_read_that_isnt_whole_or_isnt_of_today_changes_nothing() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    // Before the day's first itinerary, a list naming none is whole; one without its list of
    // itineraries is not.
    let mut planned = day.read(0);
    planned.summaries["itinerarySummaries"] = json!([]);
    planned.itineraries.clear();
    keep_live(&state, &dsp, planned.clone()).await.unwrap();
    let mut unlisted = day.read(1);
    unlisted.summaries = json!({"transporters": planned.summaries["transporters"]});
    unlisted.itineraries.clear();
    let refused = keep_live(&state, &dsp, unlisted).await.unwrap_err();
    assert_eq!(refused.code, "routes_capture_invalid");
    keep_live(&state, &dsp, day.read(1)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    let before = held(&live);

    let mut missing = day.read(2);
    missing.itineraries.pop();
    let mut lost = day.read(2);
    lost.summaries["itinerarySummaries"] = json!([]);
    lost.itineraries.clear();
    let yesterday = Day::new(&(today - 1.days()).to_string()).read(2);
    let mut finished = day.read(2);
    finished.mode = Mode::Final;
    // East of the DSP's UTC, where its day has always begun, so only the scope refuses it.
    let mut zoned = day.read(2);
    zoned.scope.timezone = "Asia/Tokyo".into();
    for (read, code, why) in [
        (
            missing,
            "routes_capture_invalid",
            "an itinerary listed missing",
        ),
        (
            lost,
            "routes_capture_invalid",
            "a list naming none once dispatched",
        ),
        (yesterday, "routes_day_not_available", "another day"),
        (finished, "routes_scope_mismatch", "a final read"),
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
    let stale = dispatch_routes::keep_live(&state, &dsp, day.read(3), revision);
    assert_eq!(stale.await.unwrap_err().code, "connection_changed");
    assert_eq!(held(&live), before);
    // One collected no later than the read kept is no read of today since.
    let earlier = keep_live(&state, &dsp, day.read(0)).await.unwrap();
    assert_eq!(earlier.changed, 0);
    assert_eq!(held(&live), before);

    let owner = common::a_user(&db);
    db.set_feature(&dsp, "routes", false, &owner).unwrap();
    let refused = keep_live(&state, &dsp, day.read(3)).await.unwrap_err();
    assert_eq!(refused.code, "routes_off");
    assert_eq!(
        clear_live(&state, &dsp).await.unwrap_err().code,
        "routes_off"
    );
    assert_eq!(held(&live), before);
}

#[tokio::test]
async fn the_live_day_is_saved_once_under_its_reads_key_and_live_route_data_kept() {
    let (_root, db, dsp, state) = ready();
    assert_eq!(save_live_day(&state, &dsp).await.unwrap(), None);
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    let read = day.read(1);
    let key = format!("live:{today}:{}", read.finished_at);
    keep_live(&state, &dsp, read).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    inactive_live_read(&live);
    // Saved again, as after a restart, it is the day's read still, saved once. An inactive
    // publication with a later timestamp and no raw responses must never supply the capture.
    for _ in 0..2 {
        assert_eq!(save_live_day(&state, &dsp).await.unwrap(), Some(true));
    }
    let historical = db.routes_db(&dsp).unwrap();
    let saved = historical
        .all("SELECT job_id,mode,active FROM route_publications", [])
        .unwrap();
    assert_eq!(saved, [json!({"job_id":key,"mode":"snapshot","active":1})]);
    assert_eq!(
        saved_phones(&db, &dsp, &today.to_string()),
        DayPhones::Read(vec![latest("driver-1", P1), latest("driver-2", P2)])
    );
    let offered = dispatch_routes_contract::live_for_dsp(&db, &dsp)
        .unwrap()
        .unwrap();
    assert_eq!(
        offered.live_day(&db, &dsp).unwrap(),
        Some(today.to_string())
    );

    // Without an active publication there is no live capture to save, even while complete
    // old responses and an unfinished publication remain in the live store.
    live.exec("UPDATE route_publications SET active=0 WHERE active=1", [])
        .unwrap();
    assert_eq!(save_live_day(&state, &dsp).await.unwrap(), None);
    live.exec(
        "UPDATE route_publications SET active=1 WHERE id<>'inactive-live'",
        [],
    )
    .unwrap();

    // A read made once its day had ended, as a window past midnight's, is the day's final.
    let midnight = dispatch_core::foundation::clock::utc((today + 1.days()).at(0, 0, 0, 0));
    keep_live(&state, &dsp, day.read(midnight - day.lists.started_at + 1))
        .await
        .unwrap();
    assert_eq!(save_live_day(&state, &dsp).await.unwrap(), Some(true));
    let saved = historical
        .one("SELECT mode FROM route_publications WHERE active=1", [])
        .unwrap();
    assert_eq!(saved, Some(json!({"mode":"final"})));
}

#[tokio::test]
async fn suspension_before_final_publication_keeps_the_live_capture_for_resumption() {
    let (_root, db, dsp, state) = ready();
    let date = today(&db, &dsp).to_string();
    let day = Day::new(&date);
    let capture = day.read(1);
    let itineraries = capture.itineraries.len();
    keep_live(&state, &dsp, capture).await.unwrap();
    let before = held(&db.routes_live_db(&dsp).unwrap());
    let heard = changed(&dsp);
    let (began, staged) = tokio::sync::oneshot::channel();
    let (release, wait) = std::sync::mpsc::channel();
    let at = dsp.clone();
    state.write(Changes::Nothing, move |db| {
        let routes = db.routes_db(&at)?;
        let began = Mutex::new(Some(began));
        routes.0.create_scalar_function(
            "last_itinerary_staged", 0, rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |_| {
                if let Some(began) = began.lock().unwrap().take() {
                    let _ = began.send(());
                    let _ = wait.recv();
                }
                Ok(0_i64)
            },
        )?;
        // Gate the final inactive itinerary after all of its data was written. No product
        // hook is needed, and no later staging guard can supply the publication refusal.
        routes.0.execute_batch(&format!(
            "CREATE TEMP TRIGGER last_itinerary_staged \
             AFTER UPDATE OF stop_count,task_count ON route_publications \
             WHEN NEW.active=0 AND (SELECT count(*) FROM itineraries WHERE publication_id=NEW.id)={itineraries} \
             BEGIN SELECT last_itinerary_staged(); END"
        ))?;
        Ok(())
    }).await.unwrap();
    let mut saving = tokio::spawn({
        let (state, dsp) = (state.clone(), dsp.clone());
        async move { save_and_clear_live(&state, &dsp).await }
    });
    tokio::select! {
        staged = staged => staged.unwrap(),
        saved = &mut saving => panic!("save ended before the last itinerary gate: {saved:?}"),
    }
    // The fixture changes platform status after the last staging turn checked it. In the
    // server this transition can occur as soon as that turn releases its shared lock.
    let suspended = common::set_dsp_status(&db, &dsp, "suspended");
    release.send(()).unwrap();
    let saved = saving.await.unwrap();
    suspended.unwrap();
    assert_eq!(saved.unwrap_err().code, "dsp_unavailable");
    let historical = db.routes_db(&dsp).unwrap();
    assert_eq!(
        historical
            .count("SELECT count(*) FROM route_publications WHERE active=1", [])
            .unwrap(),
        0
    );
    assert_eq!(
        historical
            .count("SELECT count(*) FROM itineraries", [])
            .unwrap(),
        itineraries as i64
    );
    assert_eq!(
        historical
            .count("SELECT count(*) FROM drivers", [])
            .unwrap(),
        0
    );
    assert_eq!(
        historical
            .count("SELECT count(*) FROM addresses", [])
            .unwrap(),
        0
    );
    assert_eq!(held(&db.routes_live_db(&dsp).unwrap()), before);
    assert_eq!(changed(&dsp), heard);
    drop(historical);
    let at = dsp.clone();
    state
        .write(Changes::Nothing, move |db| {
            db.routes_db(&at)?
                .0
                .execute_batch("DROP TRIGGER last_itinerary_staged")?;
            Ok(())
        })
        .await
        .unwrap();
    common::set_dsp_status(&db, &dsp, "active").unwrap();
    assert_eq!(save_and_clear_live(&state, &dsp).await.unwrap(), Some(true));
    assert!(
        held(&db.routes_live_db(&dsp).unwrap())
            .iter()
            .all(Vec::is_empty)
    );
    assert_eq!(
        saved_phones(&db, &dsp, &date),
        DayPhones::Read(vec![latest("driver-1", P1), latest("driver-2", P2)])
    );
}

#[tokio::test]
async fn clearing_empties_live_route_data_and_gives_its_space_back() {
    let (_root, db, dsp, state) = ready();
    let day = Day::new(&today(&db, &dsp).to_string());
    keep_live(&state, &dsp, day.read(1)).await.unwrap();
    let pages = |db: &Store| {
        let live = db.routes_live_db(&dsp).unwrap();
        live.count("SELECT page_count FROM pragma_page_count()", [])
            .unwrap()
    };
    inactive_live_read(&db.routes_live_db(&dsp).unwrap());
    let full = pages(&db);
    clear_live(&state, &dsp).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    for table in shared_tables() {
        let held = live
            .count(&format!("SELECT count(*) FROM {table}"), [])
            .unwrap();
        assert_eq!(held, 0, "{table}");
    }
    drop(live);
    assert!(pages(&db) < full, "{} of {full} pages", pages(&db));
    let offered = dispatch_routes_contract::live_for_dsp(&db, &dsp)
        .unwrap()
        .unwrap();
    assert_eq!(offered.live_day(&db, &dsp).unwrap(), None);
    assert_eq!(save_live_day(&state, &dsp).await.unwrap(), None);
    // Off, saving is refused, though live route data holds no day to save.
    let owner = common::a_user(&db);
    db.set_feature(&dsp, "routes", false, &owner).unwrap();
    let refused = save_live_day(&state, &dsp).await.unwrap_err();
    assert_eq!(refused.code, "routes_off");
}

#[tokio::test]
async fn a_saved_day_is_cleared_and_a_cleared_one_gives_its_space_back() {
    let (_root, db, dsp, state) = ready();
    let day = Day::new(&today(&db, &dsp).to_string());
    let free = |db: &Store| {
        let live = db.routes_live_db(&dsp).unwrap();
        live.count("SELECT freelist_count FROM pragma_freelist_count()", [])
            .unwrap()
    };
    let saved = |db: &Store| {
        let historical = db.routes_db(&dsp).unwrap();
        historical
            .all("SELECT job_id FROM route_publications WHERE active=1", [])
            .unwrap()
    };
    keep_live(&state, &dsp, day.read(1)).await.unwrap();
    assert_eq!(save_and_clear_live(&state, &dsp).await.unwrap(), Some(true));
    let offered = dispatch_routes_contract::live_for_dsp(&db, &dsp)
        .unwrap()
        .unwrap();
    assert_eq!(offered.live_day(&db, &dsp).unwrap(), None);
    let history = saved(&db);
    assert_eq!(history.len(), 1);
    assert_eq!(free(&db), 0);

    // Emptied by an earlier call that couldn't give the space back, as when its VACUUM failed:
    // the next gives it back, saving nothing.
    keep_live(&state, &dsp, day.read(2)).await.unwrap();
    let live = db.routes_live_db(&dsp).unwrap();
    live.transaction(|| {
        for table in shared_tables() {
            live.exec(&format!("DELETE FROM {table}"), [])?;
        }
        Ok(())
    })
    .unwrap();
    drop(live);
    assert!(free(&db) > 0);
    assert_eq!(save_and_clear_live(&state, &dsp).await.unwrap(), None);
    assert_eq!(free(&db), 0);
    assert_eq!(saved(&db), history);
}

#[tokio::test]
async fn driver_match_hears_of_each_driver_live_route_data_names_first() {
    let (_root, db, dsp, state) = ready();
    let mut day = Day::new(&today(&db, &dsp).to_string());
    let listed = day.summaries["itinerarySummaries"].clone();
    day.summaries["itinerarySummaries"] = json!([listed[0]]);
    day.route_summaries["transporters"] = json!([day.route_summaries["transporters"][0]]);
    keep_live(&state, &dsp, day.read(1)).await.unwrap();
    assert_eq!(changed(&dsp), 1);
    keep_live(&state, &dsp, day.read(2)).await.unwrap();
    assert_eq!(changed(&dsp), 1);
    day.summaries["itinerarySummaries"] = listed;
    keep_live(&state, &dsp, day.read(3)).await.unwrap();
    assert_eq!(changed(&dsp), 2);
}
