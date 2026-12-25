//! Live route data: today's whole reads kept in place, read by read, which must read as each read
//! collected into historical route data does, each driver's latest work phone too; what a read
//! that isn't whole changes, which is nothing; the day collected as its reading stops, which
//! empties live route data; and Driver Match told of the drivers it names. Made-up days only.
use dispatch_core::{
    State,
    db::{Db, Store, s},
    manifest::{Feature, Upkeep, events::PeopleChanged, feature, optional},
    settings, testing as common,
};
use dispatch_cortex::{
    self as cortex,
    routes::{self, Capture, Mode, Request},
};
use dispatch_routes::{LiveKept, RoutesStore, clear_live, collect_live_day};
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
            // Only historical route data's is a job's, and stores a day without some task rows,
            // marked so.
            row.remove("job_id");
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

/// How live route data reads otherwise than historical route data, table by table, once the same
/// read is the day's in both: none. Historical route data names the drivers whose
/// itineraries it holds; live route data also those only assigned to a route yet. And a collected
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
    let (key, day) = (format!("read-{}", read.finished_at), &read.scope.date);
    db.enqueue_routes(dsp, None, &key, Some(day), read.mode, 1)?;
    run(state, dsp, read).await
}
/// Keeps `read` live, then collects it into historical route data.
async fn keep_and_collect(state: &Arc<State>, db: &Store, dsp: &str, read: Capture) -> LiveKept {
    let kept = keep_live(state, dsp, read.clone()).await.unwrap();
    collect(state, db, dsp, read).await.unwrap();
    kept
}
/// The day live route data holds, as other features read it.
fn live_day(db: &Store, dsp: &str) -> Option<String> {
    let live = dispatch_routes_contract::live_for_dsp(db, dsp).unwrap();
    live.expect("Routes is on").live_day(db, dsp).unwrap()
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
async fn a_live_day_kept_in_place_reads_as_each_read_collected_whole() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let mut day = Day::new(&today.to_string());
    let listed = day.summaries["itinerarySummaries"].clone();

    // Routes planned and drivers assigned, nobody dispatched yet: whole, its drivers named.
    day.summaries["itinerarySummaries"] = json!([]);
    let planned = keep_and_collect(&state, &db, &dsp, day.read(0)).await;
    assert_eq!(planned.listed, 0);
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "planned");
    let live = db.routes_live_db(&dsp).unwrap();
    assert_eq!(live.count("SELECT count(*) FROM drivers", []).unwrap(), 2);

    // Dispatched: each on a phone of their own.
    day.summaries["itinerarySummaries"] = listed.clone();
    let dispatched = keep_and_collect(&state, &db, &dsp, day.read(1)).await;
    assert_eq!(dispatched.listed, 2);
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "dispatched");

    // One itinerary gone from the list; a task gone and another changed, an unknown stop gone.
    day.summaries["itinerarySummaries"] = json!([listed[0]]);
    let first = day.detail("itinerary-1");
    first["stops"][1]["tasks"].as_array_mut().unwrap().pop();
    first["stops"][1]["tasks"][0]["taskState"] = json!("UNDELIVERABLE");
    first["unknownStops"] = json!([]);
    let narrowed = keep_and_collect(&state, &db, &dsp, day.read(2)).await;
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
    keep_and_collect(&state, &db, &dsp, day.read(3)).await;
    assert_eq!(differences(&db, &dsp), Vec::<String>::new(), "changed");

    // Read again unchanged, nothing is written: each driver's latest phone of the day, live and as
    // collected, and none of another day.
    let again = keep_and_collect(&state, &db, &dsp, day.read(4)).await;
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
    keep_and_collect(&state, &db, &dsp, Day::new(&today).read(0)).await;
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
    assert_eq!(live_day(&db, &dsp), None);
}

/// The collections of routes queued for the DSP, each by its key and how it reads its day.
fn queued(db: &Store, dsp: &str) -> Vec<(String, String)> {
    let jobs = db.active_job_ids(dsp, routes::JOB_KIND).unwrap();
    let asked = jobs.iter().map(|job| {
        let job = db.job_row(job, Some(dsp)).unwrap();
        let request: Value = serde_json::from_str(&job.request).unwrap();
        (job.idempotency_key, s(&request, "mode").to_owned())
    });
    asked.collect()
}

#[tokio::test]
async fn a_stopped_day_is_collected_once_and_leaves_live_route_data_as_its_read_is_published() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    let free = || {
        let live = db.routes_live_db(&dsp).unwrap();
        live.count("SELECT freelist_count FROM pragma_freelist_count()", [])
            .unwrap()
    };
    let reads = || {
        let routes = db.routes_db(&dsp).unwrap();
        routes
            .all("SELECT job_id FROM route_publications WHERE active=1", [])
            .unwrap()
    };
    keep_live(&state, &dsp, day.read(1)).await.unwrap();
    // The day's collection by its schedule leaves live route data as it is.
    let scheduled = collect(&state, &db, &dsp, day.read(3)).await.unwrap();
    assert_eq!(live_day(&db, &dsp), Some(today.to_string()));

    // However often it's asked, one collection, and live route data keeps the day until then.
    for _ in 0..2 {
        collect_live_day(&state, &dsp, today).await.unwrap();
    }
    let asked = (format!("routes:live:{today}"), "snapshot".to_owned());
    assert_eq!(queued(&db, &dsp), [asked]);
    assert_eq!(live_day(&db, &dsp), Some(today.to_string()));

    // One that can't empty it changes nothing in either, and can run again.
    let live = db.routes_live_db(&dsp).unwrap();
    let rename = |from: &str, to: &str| {
        let rename = format!("ALTER TABLE {from} RENAME TO {to}");
        live.0.execute_batch(&rename).unwrap();
    };
    rename("drivers", "away");
    run(&state, &dsp, day.read(4)).await.unwrap_err();
    rename("away", "drivers");
    assert_eq!(live_day(&db, &dsp), Some(today.to_string()));
    assert_eq!(reads(), [json!({"job_id": scheduled})]);
    for job in db.active_job_ids(&dsp, routes::JOB_KIND).unwrap() {
        common::set_job_status(&db, &job, "queued").unwrap();
    }

    // Published, it empties live route data, though the day has a read collected later. Its file
    // gives the space back as the next day starts.
    run(&state, &dsp, day.read(2)).await.unwrap();
    assert_eq!(reads(), [json!({"job_id": scheduled})]);
    assert_eq!(live_day(&db, &dsp), None);
    assert!(held(&live).iter().all(Vec::is_empty));
    drop(live);
    assert!(free() > 0);
    collect_live_day(&state, &dsp, today).await.unwrap();
    assert!(queued(&db, &dsp).is_empty());
    clear_live(&state, &dsp).await.unwrap();
    assert_eq!(free(), 0);
}

#[tokio::test]
async fn a_stop_cut_off_once_its_read_was_the_days_empties_live_route_data_as_it_runs_again() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let mut day = Day::new(&today.to_string());
    keep_live(&state, &dsp, day.read(0)).await.unwrap();
    collect_live_day(&state, &dsp, today).await.unwrap();
    // Live route data's own commit fails, once historical route data has the day.
    let live = db.routes_live_db(&dsp).unwrap();
    let pinned = "CREATE TABLE pinned(id TEXT REFERENCES route_publications(id) \
                  DEFERRABLE INITIALLY DEFERRED); \
                  INSERT INTO pinned SELECT id FROM route_publications";
    live.0.execute_batch(pinned).unwrap();
    run(&state, &dsp, day.read(1)).await.unwrap_err();
    live.0.execute_batch("DROP TABLE pinned").unwrap();
    let saved = || saved_phones(&db, &dsp, &today.to_string());
    let driven = |phone| DayPhones::Read(vec![latest("driver-1", phone), latest("driver-2", P2)]);
    assert_eq!(saved(), driven(P1));
    assert_eq!(live_day(&db, &dsp), Some(today.to_string()));

    common::set_every_status(&db, "queued").unwrap();
    day.phone(0, P3);
    run(&state, &dsp, day.read(2)).await.unwrap();
    assert_eq!(saved(), driven(P3));
    assert_eq!(live_day(&db, &dsp), None);
}

#[tokio::test]
async fn a_stopped_day_is_collected_as_it_would_be_then_and_only_while_the_dsp_keeps_it() {
    let (_root, db, dsp, state) = ready();
    let owner = common::a_user(&db);
    let today = today(&db, &dsp);
    let yesterday = today - 1.days();
    keep_live(&state, &dsp, Day::new(&today.to_string()).read(0))
        .await
        .unwrap();

    // Over, as when the server was down as it stopped, it's read as final. Asked again when it
    // would be read otherwise, as at another station, that collection stands.
    let stop = |day| collect_live_day(&state, &dsp, day);
    stop(yesterday).await.unwrap();
    let station = |code: &str| db.set_profile(&dsp, json!({"stationCode":code})).unwrap();
    station("TST2");
    stop(yesterday).await.unwrap();
    station("TST1");
    let asked = (format!("routes:live:{yesterday}"), "final".to_owned());
    assert_eq!(queued(&db, &dsp), [asked]);
    // Published, it leaves live route data the day it holds since.
    let mut read = Day::new(&yesterday.to_string()).read(0);
    read.mode = Mode::Final;
    run(&state, &dsp, read).await.unwrap();
    assert_eq!(live_day(&db, &dsp), Some(today.to_string()));

    // A day its window has passed is left, and nothing is queued with Cortex disconnected or
    // Routes off.
    let mut sections = dispatch_routes::FEATURE.settings.iter();
    let retention = sections.find(|s| s.id == "routes.retention").unwrap();
    settings::save(&db, &dsp, &owner, retention, &json!({"days":30}), 0, true).unwrap();
    stop(today - 31.days()).await.unwrap();
    common::disable_connection(&db, &dsp, cortex::PROVIDER).unwrap();
    assert_eq!(stop(today).await.unwrap_err().code, "connection_required");
    db.set_feature(&dsp, "routes", false, &owner).unwrap();
    assert_eq!(stop(today).await.unwrap_err().code, "routes_off");
    assert!(queued(&db, &dsp).is_empty());
}

#[tokio::test]
async fn a_read_naming_no_itinerary_is_refused_for_a_day_that_has_one() {
    let (_root, db, dsp, state) = ready();
    let today = today(&db, &dsp);
    let day = Day::new(&today.to_string());
    let lost = |after| {
        let mut read = day.read(after);
        read.summaries["itinerarySummaries"] = json!([]);
        read.itineraries.clear();
        read
    };
    let own = DayPhones::Read(vec![latest("driver-1", P1), latest("driver-2", P2)]);
    // Live route data has some, which its stop's collection leaves there.
    keep_live(&state, &dsp, day.read(0)).await.unwrap();
    collect_live_day(&state, &dsp, today).await.unwrap();
    let refused = run(&state, &dsp, lost(1)).await.unwrap_err();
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
