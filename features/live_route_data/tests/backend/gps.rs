use super::*;
use serde_json::json;

fn request() -> source::Request {
    source::Request {
        collection: source::Collection::Routes,
        mode: source::Mode::Snapshot,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: Some("area-1".into()),
        provider: Some("company-1".into()),
    }
}

fn lists() -> source::Lists {
    source::fixture(&request()).unwrap().lists
}

#[test]
fn partial_batches_age_confirmed_positions_without_moving_drivers_backwards() {
    let now = 1_800_000_000_000_i64;
    let mut lists = lists();
    lists.finished_at = now;
    for person in lists.summaries["transporters"].as_array_mut().unwrap() {
        person["lastLocation"] = json!({"latitude":45.0, "longitude":-120.0});
    }
    lists.summaries["transporters"][1]["lastLocation"]["epochTimestamp"] = json!(now - LIFETIME_MS);
    let (drivers, fixes) = shape::drivers(&lists);
    let mut initial = Positions::default();
    initial.apply_lists(fixes, now, now);
    assert_eq!(initial.samples.len(), 1);
    assert!(!initial.samples["itinerary-1"].reported);
    initial.expire(now + LIFETIME_MS);
    assert!(initial.samples.is_empty());
    assert!(initial.last_known.is_empty());
    let mut gps = Positions::default();
    let point = |driver: &str, at: i64| {
        json!({"transporterId":driver, "epochTimestamp":at,
        "geocode":{"latitude":42.0,"longitude":-122.25}})
    };
    let row = point("driver-1", now);
    let merge = |gps: &mut Positions, rows: Value| {
        gps.merge(
            &lists.scope,
            &drivers,
            &json!({"transportersLocation":rows}),
            now,
        )
    };
    assert!(merge(&mut gps, json!([row])));
    for invalid in [
        json!([point("driver-1", now - 1)]),
        json!([point("driver-1", now + 60_000)]),
        json!([point("driver-2", now), point("driver-2", now)]),
        json!([point("driver-2", now - LIFETIME_MS)]),
        json!([point("foreign", now)]),
        json!([{"transporterId":"driver-2", "epochTimestamp":now, "geocode":{"latitude":0,"longitude":0}}]),
        json!([]),
    ] {
        assert!(!merge(&mut gps, invalid));
    }
    let mut foreign = point("driver-2", now);
    foreign["serviceAreaId"] = json!("another");
    assert!(!merge(&mut gps, json!([foreign])));
    assert!(merge(&mut gps, json!([point("driver-2", now - 1000)])));
    assert_eq!(gps.samples.len(), 2);
    assert_eq!(gps.samples["itinerary-1"].at, now);
    gps.expire(now + LIFETIME_MS - 500);
    assert_eq!(gps.samples.len(), 1);
    assert_eq!(gps.samples["itinerary-1"].at, now);
    gps.expire(now + LIFETIME_MS);
    assert!(gps.samples.is_empty());
    assert_eq!(gps.revision, 4);
    assert_eq!(gps.last_known["itinerary-1"].at, now);
    assert_eq!(gps.last_known["itinerary-2"].at, now - 1000);
    gps.expire(now + 3_600_000);
    assert_eq!(gps.revision, 4);
    let mut next = Positions::default();
    next.inherit(&gps, "itinerary-1");
    next.apply_lists(shape::drivers(&lists).1, now + 3_600_000, now + 3_600_000);
    assert!(next.samples.is_empty());
    assert_eq!(next.last_known.len(), 1);
    assert_eq!(next.last_known["itinerary-1"].point.latitude, 42.0);
    let fresh = now + 3_600_000;
    assert!(next.merge(
        &lists.scope,
        &drivers,
        &json!({"transportersLocation":[point("driver-1", fresh)]}),
        fresh
    ));
    assert!(next.last_known.is_empty());
    assert_eq!(next.samples["itinerary-1"].at, fresh);
}

#[test]
fn both_lists_compete_on_freshness_before_using_an_untimed_fallback() {
    let mut lists = lists();
    let now = lists.finished_at;
    let fix =
        |lat, at: Option<i64>| json!({"latitude":lat, "longitude":-120.0, "epochTimestamp":at});
    for first in [
        fix(41.0, Some(now - LIFETIME_MS)),
        fix(41.0, Some(now + SKEW_MS + 1)),
        fix(41.0, Some(now - 10_000)),
        fix(41.0, None),
        json!({"latitude":0,"longitude":0,"epochTimestamp":now}),
    ] {
        lists.summaries["transporters"][0]["lastLocation"] = first;
        lists.route_summaries["transporters"][0]["lastLocation"] = fix(42.0, Some(now - 1));
        let mut gps = Positions::default();
        gps.apply_lists(shape::drivers(&lists).1, now, now);
        assert_eq!(gps.samples["itinerary-1"].point.latitude, 42.0);
    }
    lists.summaries["transporters"][0]["lastLocation"] = fix(43.0, Some(now));
    let mut gps = Positions::default();
    gps.apply_lists(shape::drivers(&lists).1, now, now);
    assert_eq!(gps.samples["itinerary-1"].point.latitude, 43.0);
}

#[test]
fn an_untimed_point_ages_even_while_another_list_has_a_timed_fix() {
    let mut lists = lists();
    let now = lists.finished_at;
    lists.summaries["transporters"][0]["lastLocation"] =
        json!({"latitude":41.0,"longitude":-120.0});
    lists.route_summaries["transporters"][0]["lastLocation"] = json!({
        "latitude":42.0,"longitude":-120.0,"epochTimestamp":now
    });
    let mut previous = Positions::default();
    previous.apply_lists(shape::drivers(&lists).1, now, now);
    assert_eq!(previous.samples["itinerary-1"].point.latitude, 42.0);
    for minute in 1..=5 {
        lists.finished_at = now + minute * 60_000;
        let mut gps = Positions::default();
        gps.inherit(&previous, "itinerary-1");
        gps.apply_lists(
            shape::drivers(&lists).1,
            lists.finished_at,
            lists.finished_at,
        );
        previous = gps;
    }
    assert!(previous.samples.is_empty());
    assert_eq!(previous.last_known["itinerary-1"].at, now);
}

#[tokio::test]
async fn a_poll_cannot_resurrect_an_unchanged_untimed_point_or_lose_a_reply() {
    use super::super::{Day, Publication};
    use dispatch_core::testing;
    testing::install(
        &[&cortex::COLLECTOR],
        &[&dispatch_routes::FEATURE, &crate::FEATURE],
    );
    let (_root, store, dsp) = testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let day = Arc::new(Day::default());
    let publish = |lists: &source::Lists| {
        Publication::prepare(&reading, &day, lists, 1, request(), None).publish(&dsp);
        day.latest.lock().unwrap().clone().unwrap()
    };
    let mut lists = lists();
    let now = db::now();
    let point = json!({"latitude":42.0,"longitude":-120.0});
    lists.summaries["transporters"][0]["lastLocation"] = point.clone();
    lists.finished_at = now - LIFETIME_MS;
    let first = publish(&lists);
    assert!(first.gps.lock().unwrap().samples.is_empty());
    lists.finished_at = now - 20_000;
    let sent = publish(&lists);
    assert!(sent.gps.lock().unwrap().samples.is_empty());

    // A delayed list publication cannot discard a fix accepted after the lists finished.
    lists.finished_at = now - 15_000;
    let newer = json!({"transportersLocation":[
        {"transporterId":"driver-2","epochTimestamp":now,"geocode":point}
    ]});
    assert!(sent.receive(&dsp, &newer));
    let delayed = publish(&lists);
    assert_eq!(delayed.gps.lock().unwrap().samples["itinerary-2"].at, now);

    // A poll lands after the reply's authority check, before it takes the GPS lock.
    lists.summaries["transporters"][0]["lastLocation"]["latitude"] = json!(43.0);
    lists.finished_at += 1;
    let latest = publish(&lists);
    assert_eq!(
        latest.gps.lock().unwrap().samples["itinerary-1"]
            .point
            .latitude,
        43.0
    );
    let body = json!({"transportersLocation":[
        {"transporterId":"driver-1","epochTimestamp":now,"geocode":point}
    ]});
    assert!(sent.receive(&dsp, &body));
    {
        let mut gps = latest.gps.lock().unwrap();
        assert!(gps.samples["itinerary-1"].reported);
        assert_eq!(gps.samples["itinerary-1"].point.latitude, 42.0);
        gps.expire(now + LIFETIME_MS);
    }
    lists.finished_at += 1;
    let continued = publish(&lists);
    assert_eq!(
        continued.gps.lock().unwrap().last_known["itinerary-1"].at,
        now
    );
    lists.finished_at += 1;
    lists.summaries["itinerarySummaries"][0]["transporterId"] = json!("replacement");
    let replaced = publish(&lists);
    assert!(
        !replaced
            .gps
            .lock()
            .unwrap()
            .last_known
            .contains_key("itinerary-1")
    );
    lists.finished_at += 1;
    lists.summaries["itinerarySummaries"][0]["transporterId"] = json!("driver-1");
    let restored = publish(&lists);
    assert!(
        !restored
            .gps
            .lock()
            .unwrap()
            .last_known
            .contains_key("itinerary-1")
    );
}

#[test]
fn rescue_during_a_batch_only_discards_discontinuous_assignments() {
    let mut lists = lists();
    let now = lists.finished_at;
    let rows: Vec<_> = (0..55)
        .map(|i| {
            json!({
                "itineraryId":format!("route-{i}"),"transporterId":format!("person-{i}"),
                "companyId":lists.scope.provider
            })
        })
        .collect();
    lists.summaries["itinerarySummaries"] = json!(rows);
    let (sent, _) = shape::drivers(&lists);
    let (mut active, _) = shape::drivers(&lists);
    active[1].transporter = "replacement".into();
    let points: Vec<_> = sent
        .iter()
        .map(|d| {
            json!({"transporterId":d.transporter,
        "epochTimestamp":now, "geocode":{"latitude":42.0,"longitude":-122.25}})
        })
        .collect();
    let body = json!({"transportersLocation":points});
    let mut gps = Positions::default();
    assert!(gps.merge(&lists.scope, continuous(&sent, &active), &body, now));
    assert_eq!(gps.samples.len(), 54);
    assert!(!gps.samples.contains_key("route-1"));
    // A driver returning before the reply still starts a new assignment.
    active[1].transporter = sent[1].transporter.clone();
    active[1].shown.assignment_at += 1;
    assert!(!gps.merge(&lists.scope, continuous(&sent, &active), &body, now));
    assert!(!gps.samples.contains_key("route-1"));
}

#[test]
fn package_changes_reopen_enrichment_but_delivery_progress_and_stop_regrouping_do_not() {
    let mut lists = lists();
    let (original, _) = shape::drivers(&lists);
    let next = |lists: &source::Lists| {
        let (mut drivers, _) = shape::drivers(lists);
        let mut driver = drivers.remove(0);
        driver.inherit_enrichment(&original[0]);
        driver
    };
    original[0].enrichment.complete();
    let row = &mut lists.summaries["itinerarySummaries"][0];
    row["packageSummary"]["DELIVERED"] = json!(1);
    row["stopProgress"]["total"] = json!(1);
    assert!(!next(&lists).enrichment.due(shape::Readiness::default()));
    lists.summaries["itinerarySummaries"][0]["totalPackages"] = json!(3);
    let changed = next(&lists);
    original[0].enrichment.complete();
    assert!(changed.enrichment.due(shape::Readiness::default()));
    lists.summaries["itinerarySummaries"][0]["totalPackages"] = json!(2);
    lists.summaries["itinerarySummaries"][0]["rescueActions"] = json!([{"action":"RECEIVE"}]);
    assert!(next(&lists).enrichment.due(shape::Readiness::default()));
    assert!(original[0].enrichment.reopen());
    assert!(original[0].enrichment.due(shape::Readiness::default()));
}

#[tokio::test(start_paused = true)]
async fn only_quiet_missing_ids_wait_longer_and_readiness_wakes_them_once() {
    use super::super::cache::ShiftCache;
    let shift = ShiftCache::default();
    let mut lists = lists();
    let now = lists.finished_at;
    let row = &mut lists.summaries["itinerarySummaries"][0];
    row["executionStatus"] = json!("NOT_DEPARTED");
    row["waveStartTime"] = json!(now + 60 * 60_000);
    row["projectedCompletionTime"] = json!(null);
    row["transporterTimeAttributes"] = json!({});
    row["lastStopExecutionTime"] = json!(null);
    row["lastDriverEventTime"] = json!(null);
    row["completedLocations"] = json!(0);
    row["stopProgress"] = json!({"total": 5,"completed":0,"inProgress":0});
    row["rescueActions"] = json!([]);
    row["packageSummary"] = json!({"REMAINING": 2});
    let d = shape::drivers(&lists).0.remove(0);
    let load = &d.enrichment;
    let tasks = || {
        vec![shape::StopTaskRef {
            parcel_id: "one".into(),
            query: Some(source::TaskDetailQuery {
                task_type: "DROP_OFF".into(),
                tr_id: "q".into(),
            }),
            tracking: None,
            delivered: false,
        }]
    };
    let due = |lists: &source::Lists| {
        let mut fresh = shape::drivers(lists).0.remove(0);
        fresh.inherit_enrichment(&d);
        fresh.enrichment.due(fresh.readiness)
    };
    // Thirty one-minute polls, starting far enough before the wave that
    // all polls are quiet. No provider latency in this simulation.
    let quiet = super::super::cache::Enrichment::default();
    let ordinary = super::super::cache::Enrichment::default();
    let mut attempts = [0; 2];
    for _ in 0..30 {
        for (i, (plan, readiness)) in [
            (&quiet, d.readiness),
            (&ordinary, shape::Readiness::default()),
        ]
        .into_iter()
        .enumerate()
        {
            if plan.due(readiness) {
                attempts[i] += 1;
                plan.remember(None, tasks(), readiness, &shift);
            }
        }
        tokio::time::advance(Duration::from_secs(60)).await;
    }
    assert_eq!(attempts, [3, 6]);

    assert!(due(&lists));
    load.remember(None, tasks(), d.readiness, &shift);
    tokio::time::advance(Duration::from_secs(300)).await;
    assert!(!due(&lists));
    let mut early = lists.clone();
    early.summaries["itinerarySummaries"][0]["projectedCompletionTime"] = json!(now + 60_000);
    assert!(due(&early));
    let mut active = lists.clone();
    active.summaries["itinerarySummaries"][0]["latestTaskExecutionTime"] = json!(now);
    assert!(due(&active));
    let mut near = lists.clone();
    near.finished_at += 55 * 60_000;
    assert!(due(&near));
    tokio::time::advance(Duration::from_secs(300)).await;
    assert!(due(&lists));
    // An unsuccessful lookup on entry into the five-minute window must
    // not mask the next signal, even though the delay stays five minutes.
    let missing = |lists: &source::Lists| {
        let driver = shape::drivers(lists).0.remove(0);
        load.remember(None, tasks(), driver.readiness, &shift);
        assert!(!due(lists));
    };
    missing(&near);
    tokio::time::advance(Duration::from_secs(60)).await;
    let mut departed = near.clone();
    departed.finished_at += 60_000;
    departed.summaries["itinerarySummaries"][0]["transporterTimeAttributes"]["actualDepartureTime"] =
        json!(departed.finished_at);
    assert!(due(&departed));
    missing(&departed);
    let row = &mut departed.summaries["itinerarySummaries"][0];
    row["latestTaskExecutionTime"] = json!(departed.finished_at);
    assert!(due(&departed));
    missing(&departed);
    // Continuing activity should not turn retries into a read every poll.
    departed.summaries["itinerarySummaries"][0]["latestTaskExecutionTime"] =
        json!(departed.finished_at + 60_000);
    assert!(!due(&departed));
    departed.summaries["itinerarySummaries"][0]["waveStartTime"] =
        json!(departed.finished_at + 60_000);
    assert!(due(&departed));
    missing(&departed);
    tokio::time::advance(Duration::from_secs(300)).await;
    assert!(due(&departed));
    load.remember(None, tasks(), d.readiness, &shift);
    load.remember(Some("ready".into()), tasks(), d.readiness, &shift);
    assert!(due(&lists));
    assert_eq!(load.remaining(&shift).unwrap().0, "ready");
    // Actual provider failures and partial responses keep their own cooldown.
    load.defer();
    assert!(!due(&early));
    tokio::time::advance(Duration::from_secs(300)).await;
    assert!(due(&lists));
}

#[test]
fn task_activity_and_offsetting_issues_block_a_stable_summary_prediction() {
    let mut lists = lists();
    let row = &mut lists.summaries["itinerarySummaries"][0];
    row["latestTaskExecutionTime"] = json!(1_800_000_000_000_i64);
    row["packageSummary"]["MISSING"] = json!(1);
    let baseline = shape::drivers(&lists).0.remove(0);
    assert!(baseline.signals.is_some());
    for (key, value) in [
        ("latestTaskExecutionTime", json!(1_800_000_002_000_i64)),
        ("lastDriverEventTime", json!(null)),
        (
            "packageSummary",
            json!({"DELIVERED":2, "REMAINING":0, "RETURNED":1}),
        ),
    ] {
        let mut changed = lists.clone();
        changed.summaries["itinerarySummaries"][0][key] = value;
        let driver = shape::drivers(&changed).0.remove(0);
        assert_eq!(baseline.shown.issues, driver.shown.issues);
        assert_ne!(baseline.signals, driver.signals);
    }
}
