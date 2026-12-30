use super::*;
use crate::backend::map::shape;
use dispatch_cortex::routes;
use serde_json::json;

#[tokio::test]
async fn a_scheduled_scan_prepares_both_tabs_with_no_viewer_or_duplicate_itineraries() {
    use crate::backend::{
        map::{Day, Publication, scan::scan_routes},
        reader::tests::{read_live, response, stand_in_with},
    };
    use dispatch_core::{
        accounts::{SessionLifetime, SignIn},
        db,
        foundation::{clock, config::Site},
        testing,
    };
    let (_root, mut store, dsp, _) = read_live();
    let owner = testing::platform_owner(&store);
    store.set_feature(&dsp, SWITCH, true, &owner).unwrap();
    let hour = clock::local(&jiff::tz::TimeZone::UTC, db::now()).hour();
    let zone = format!("Etc/GMT{:+}", i32::from(hour) - 11);
    testing::set_dsp(&store, &dsp, "Fixture Logistics", &zone).unwrap();
    let request = dispatch_routes::live_request(&store, &dsp).unwrap();
    let sample = routes::fixture(&request).unwrap();
    // Both routes have finished, so tote capture alone would never read them.
    let itinerary = |i: usize| {
        response(200, None, &sample.itineraries[i].detail.text().unwrap())
            .replace("text/html", "application/json")
    };
    let key = response(
        200,
        None,
        r#"{"hmacSession":{"sessionKey":"fixture","sessionId":"key"}}"#,
    );
    let (sent, mut requests) = tokio::sync::mpsc::unbounded_channel();
    let (session, server) =
        stand_in_with(vec![key.clone(), itinerary(1), itinerary(0)], move |req| {
            if req.contains("itineraryId=") {
                sent.send(req.to_owned()).unwrap();
            }
        })
        .await;
    store.config.fixture_url = Some(session.origin.clone());
    let state = State::new(store.config.clone()).unwrap();
    let reading = testing::reading(&state, &store, &dsp, &crate::FEATURE).unwrap();
    let revision = store
        .readable_revision(&dsp, dispatch_cortex::PROVIDER)
        .unwrap()
        .unwrap();
    let day = Arc::new(Day::default());
    let mut native = routes::Native::new(&session).unwrap();
    native.measure_into(&day.traffic);
    Publication::prepare(
        &reading,
        &day,
        &sample.lists,
        revision,
        request.clone(),
        Some(&native),
    )
    .publish(&dsp);
    tokio::time::timeout(
        Duration::from_secs(10),
        scan_routes(&state, &dsp, &day, true),
    )
    .await
    .unwrap();
    assert!(
        requests
            .try_recv()
            .unwrap()
            .contains("itineraryId=itinerary-2")
    );
    assert!(
        requests
            .try_recv()
            .unwrap()
            .contains("itineraryId=itinerary-1")
    );
    server.await.unwrap();

    // The first viewer arrives after the stand-in is gone.
    let raw = state
        .login(
            SignIn {
                email: "owner@example.test".into(),
                password: "test-password-long".into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap()
        .session;
    let auth = store.authenticate(&raw, &Site::Admin).unwrap();
    let member = store.context(&auth, &dsp, "live_route_data.view").unwrap();
    for view in ["all", "issues"] {
        let answer = read(&store, &state, &member, view, None, false).unwrap();
        assert_eq!(answer.loaded, 2);
        assert!(!answer.refreshing);
        assert_eq!(answer.package_issues, 1);
        let stops = answer
            .routes
            .unwrap()
            .into_iter()
            .flat_map(|r| r.stops.clone());
        if view == "all" {
            assert_eq!(
                stops.count(),
                answer.left + answer.completed + answer.issues
            );
        } else {
            assert_eq!(stops.flat_map(|s| s.exceptions.unwrap()).count(), 1);
        }
    }

    let counts: HashMap<_, _> = day.traffic.take().into_iter().collect();
    assert_eq!(counts["itinerary_requests"], 2);
    let roster = day.latest.lock().unwrap().clone().unwrap();
    let id = "itinerary-2";
    let stop_id = "stop-2-2";
    let assignment = roster.driver(id).unwrap().shown.assignment_at;
    let scope = roster.overview.lock().unwrap().scope().unwrap();
    // Evict all full routes. Neither a cold shift-cache hit nor a miss opens one.
    *roster.cached.lock().unwrap() = Default::default();
    let card = |scope: &str| {
        popup(&store, &state, &member, id, assignment, scope, stop_id)
            .unwrap()
            .unwrap()
    };
    assert!(card(&scope).packages[1].notes.is_empty());
    roster.shift.record_details(
        &[routes::TaskDetailQuery {
            tr_id: "ref-14".into(),
            task_type: "DROP_OFF".into(),
        }],
        &[routes::TaskDetail {
            tr_id: "ref-14".into(),
            notes: vec!["Side door".into()],
            access_codes: vec!["4321".into()],
            bag: Some("Red 27".into()),
            ..Default::default()
        }],
        &HashMap::new(),
    );
    for _ in 0..100 {
        let selected = card(&scope);
        assert_eq!(selected.packages.len(), 2);
        assert!(selected.packages[0].access_codes.is_empty());
        assert_eq!(selected.packages[1].access_codes, ["4321"]);
        assert_eq!(selected.packages[1].tote.as_deref(), Some("Red 27"));
        assert_eq!(selected.packages[1].notes, ["Side door"]);
    }
    assert!(roster.cached(id).is_none());
    assert!(day.traffic.take().is_empty());

    // A replacement has pending tote work. If its itinerary fails validation,
    // falling through to tote capture must not repeat that same provider call.
    let mut lists = sample.lists;
    lists.finished_at += 1;
    let first = &mut lists.summaries["itinerarySummaries"][0];
    first["transporterId"] = json!("replacement");
    first["stopProgress"]["completed"] = json!(0);
    let (session, server) = stand_in_with(vec![key.clone(), itinerary(0)], |_| {}).await;
    let mut native = routes::Native::new(&session).unwrap();
    native.measure_into(&day.traffic);
    Publication::prepare(
        &reading,
        &day,
        &lists,
        revision,
        request.clone(),
        Some(&native),
    )
    .publish(&dsp);
    tokio::time::timeout(
        Duration::from_secs(10),
        scan_routes(&state, &dsp, &day, true),
    )
    .await
    .unwrap();
    let counts: HashMap<_, _> = day.traffic.take().into_iter().collect();
    assert_eq!(counts["itinerary_requests"], 1);
    server.await.unwrap();
    assert_eq!(
        read(&store, &state, &member, "drivers", None, false)
            .unwrap()
            .loaded,
        1
    );

    // The second driver's map survived. Its prior package membership did not.
    let latest = day.latest.lock().unwrap().clone().unwrap();
    let next_scope = latest.overview.lock().unwrap().scope().unwrap();
    let carried = card(&next_scope);
    assert_eq!(carried.summary.count, 2);
    assert!(carried.packages.is_empty());
    assert!(
        popup(&store, &state, &member, id, assignment, &scope, stop_id)
            .unwrap()
            .is_none()
    );
    assert!(day.traffic.take().is_empty());

    // A good itinerary that no longer fits on the map can still supply its
    // pending parcel queries. Capture the tote before delivery clears it.
    lists.finished_at += 1;
    lists.summaries["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
        .truncate(1);
    lists.summaries["itinerarySummaries"][0]["transporterId"] = json!("driver-1");
    let mut pending: serde_json::Value =
        serde_json::from_str(&sample.itineraries[0].detail.text().unwrap()).unwrap();
    pending["itineraryDetails"]["rmsRouteId"] = json!("rms-1");
    let task = &mut pending["itineraryDetails"]["stops"][1]["tasks"][0];
    task["taskState"] = json!("YOU_ARE_NEXT");
    task["executionStatus"] = json!("PENDING");
    let parcel = json!({"trDetails": [{"trId":"ref-3", "bagName":"Yellow 427"}]});
    let reply = |data: serde_json::Value| {
        response(200, None, &data.to_string()).replace("text/html", "application/json")
    };
    let (session, server) = stand_in_with(vec![key, reply(pending), reply(parcel)], |_| {}).await;
    let mut native = routes::Native::new(&session).unwrap();
    native.measure_into(&day.traffic);
    Publication::prepare(&reading, &day, &lists, revision, request, Some(&native)).publish(&dsp);
    let roster = day.latest.lock().unwrap().clone().unwrap();
    roster.overview.lock().unwrap().counts[0] = MAX_STOPS;
    tokio::time::timeout(
        Duration::from_secs(10),
        scan_routes(&state, &dsp, &day, true),
    )
    .await
    .unwrap();
    let counts: HashMap<_, _> = day.traffic.take().into_iter().collect();
    assert_eq!(counts["itinerary_requests"], 1);
    assert_eq!(counts["task_requests"], 1);
    server.await.unwrap();
    assert_eq!(
        roster
            .shift
            .lookup(None, Some("TBA000000000001"))
            .tote
            .as_deref(),
        Some("Yellow 427")
    );
    assert!(roster.overview.lock().unwrap().routes.is_empty());
}

fn fleet(size: usize) -> (routes::Lists, LiveRouteDetail) {
    let mut sample = routes::fixture(&routes::Request {
        collection: routes::Collection::Routes,
        mode: routes::Mode::Snapshot,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: Some("area-1".into()),
        provider: Some("company-1".into()),
    })
    .unwrap();
    let lists = &mut sample.lists;
    let template = lists.summaries["itinerarySummaries"][0].clone();
    lists.summaries["itinerarySummaries"] = (0..size)
        .map(|n| {
            let mut row = template.clone();
            row["itineraryId"] = json!(format!("route-{n}"));
            row["transporterId"] = json!(format!("driver-{n}"));
            row["packageSummary"] = json!({"MISSING": u32::from(n == size - 1)});
            row
        })
        .collect::<serde_json::Value>();
    let detail = shape::detail(sample.itineraries.pop().unwrap(), 1, &Default::default())
        .unwrap()
        .detail;
    (sample.lists, detail)
}

#[tokio::test(start_paused = true)]
async fn continuous_maps_share_only_visible_changes_and_reset_when_a_load_expires() {
    let (lists, mut detail) = fleet(2);
    let drivers = shape::drivers(&lists).0;
    let old = drivers.iter().map(|d| (d.id(), d)).collect();
    let mut first = Index::default();
    for d in &drivers {
        detail.id = d.id().into();
        first.remember(&detail, d.shown.assignment_at);
    }
    let all = first.snapshot(1, "all", None, true, false).unwrap();
    let issues = first.snapshot(1, "issues", None, true, false).unwrap();
    let second_viewer = first.snapshot(1, "all", None, true, false).unwrap();
    let shared = &all.routes.as_ref().unwrap()[0];
    assert!(Arc::ptr_eq(shared, &second_viewer.routes.unwrap()[0]));
    assert!(shared.stops.iter().all(|s| s.exceptions.is_none()));
    let mut next = Index::default();
    next.inherit(&mut first, &drivers, &old);
    let assignment = drivers[1].shown.assignment_at;
    next.remember(&detail, assignment);
    let unchanged = next
        .snapshot(2, "all", Some(&all.cursor), true, false)
        .unwrap();
    assert_eq!(unchanged.updated_at, 2);
    assert_eq!(unchanged.cursor, all.cursor);
    assert!(unchanged.routes.is_none());
    // A late request against the retired poll must not fork the live cursor.
    assert_ne!(first.scope().unwrap(), next.scope().unwrap());
    let exception = detail.stops[0]
        .packages
        .iter_mut()
        .find(|p| p.exception.is_some())
        .unwrap();
    exception.tracking = Some("replacement".into());
    next.remember(&detail, assignment);
    let unchanged = next
        .snapshot(2, "all", Some(&all.cursor), true, false)
        .unwrap();
    assert_eq!(unchanged.routes.unwrap().len(), 0);
    let changed = next
        .snapshot(2, "issues", Some(&issues.cursor), true, false)
        .unwrap();
    let rows = changed.routes.unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, detail.id);
    assert_eq!(
        rows[0].stops[0].exceptions.as_ref().unwrap()[0]
            .tracking
            .as_deref(),
        Some("replacement")
    );
    for parcel in &mut detail.stops[0].packages {
        parcel.exception = None;
        parcel.status = "delivered";
    }
    next.remember(&detail, assignment);
    let cleared = next
        .snapshot(2, "issues", Some(&changed.cursor), true, false)
        .unwrap();
    let rows = cleared.routes.unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].stops.is_empty());
    assert_eq!(cleared.package_issues, 1);
    assert_eq!(cleared.completed, 1);
    tokio::time::advance(EXPIRE).await;
    let old_scope = next.scope().unwrap();
    assert!(next.visible(&detail.id, assignment, &old_scope).is_none());
    let mut expired = Index::default();
    expired.inherit(&mut next, &drivers, &old);
    let empty = expired
        .snapshot(3, "issues", Some(&cleared.cursor), true, false)
        .unwrap();
    assert!(empty.base.is_none() && empty.routes.unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn failed_task_probes_leave_a_turn_for_the_rest_of_the_fleet() {
    use crate::backend::map::retry::Lane;
    use dispatch_core::Error;
    use routes::Failure;

    let (lists, mut detail) = fleet(55);
    let mut drivers = shape::drivers(&lists).0;
    let shift = ShiftCache::default();
    let mut index = Index::default();
    for driver in &mut drivers {
        driver.shown.completed = 0;
        detail.id = driver.id().into();
        index.remember(&detail, driver.shown.assignment_at);
    }
    let gate = &shift.protection.tasks;
    let mut reached = 0;
    for _ in 0..2 {
        while let Some(Work::Totes(driver)) = index.work(&drivers, None, Some(&shift)) {
            let load = &driver.enrichment;
            let answer = gate
                .request(load, Some(Lane::Background), 10, false, async {
                    if matches!(driver.id(), "route-0" | "route-1" | "route-2") {
                        return Err(Failure::Unavailable(Error::new(
                            "provider_unavailable",
                            502,
                        )));
                    }
                    Ok(())
                })
                .await;
            match answer {
                Ok(()) => {
                    reached += 1;
                    load.complete();
                }
                Err(Failure::Unavailable(_)) => load.defer(),
                Err(Failure::Stopped(_)) => break,
                Err(_) => panic!("unexpected failure"),
            }
        }
        tokio::time::advance(Duration::from_secs(30)).await;
    }
    assert_eq!(reached, 52);
    let counts: HashMap<_, _> = gate.counts().into_iter().collect();
    assert_eq!(counts["task_failed_loads"], 3);
    assert_eq!(counts["task_failed_batch_items"], 40);
}

#[tokio::test(start_paused = true)]
async fn a_fresh_open_during_backoff_keeps_only_still_assigned_unanswered_tasks() {
    use crate::backend::map::{RouteTaskIndex, retry::Lane};
    use dispatch_core::Error;
    let (lists, mut detail) = fleet(3);
    let mut drivers = shape::drivers(&lists).0;
    drivers[2].shown.completed = 0;
    let shift = ShiftCache::default();
    let gate = &shift.protection.tasks;
    for driver in &drivers {
        let _ = gate
            .request(
                &driver.enrichment,
                Some(Lane::Background),
                2,
                false,
                async {
                    Err::<(), _>(routes::Failure::Unavailable(Error::new(
                        "provider_unavailable",
                        502,
                    )))
                },
            )
            .await;
    }
    let task = |id: &str, delivered| shape::StopTaskRef {
        parcel_id: id.into(),
        query: Some(routes::TaskDetailQuery {
            tr_id: id.into(),
            task_type: "DROP_OFF".into(),
        }),
        tracking: None,
        delivered,
    };
    let route = |id: &str, tasks| RouteTaskIndex {
        rms_route_id: Some(id.into()),
        stops: HashMap::from([("stop".into(), tasks)]),
    };
    drivers[2].remember_route(
        &route("doc", vec![task("kept", false), task("moved", false)]),
        &shift,
    );
    let mut fresh = shape::drivers(&lists).0.remove(2);
    fresh.inherit_enrichment(&drivers[2]);
    fresh.shown.completed = fresh.shown.total;
    let delivered = vec![
        task("kept", true),
        task("new", true),
        task("undeliverable", false),
    ];
    fresh.remember_route(&route("doc", delivered.clone()), &shift);
    let mut index = Index::default();
    detail.id = fresh.id().into();
    index.remember(&detail, fresh.shown.assignment_at);
    let poll = std::slice::from_ref(&fresh);
    assert!(index.work(poll, None, Some(&shift)).is_none());
    tokio::time::advance(Duration::from_secs(30)).await;
    let Some(Work::Totes(driver)) = index.work(poll, None, Some(&shift)) else {
        panic!("missing recovery lookup");
    };
    let (doc, work) = driver.enrichment.remaining(&shift).unwrap();
    assert_eq!(doc, "doc");
    assert_eq!(
        shift.missing_queries(&work),
        [task("kept", true).query.unwrap()]
    );
    fresh.remember_route(&route("other", delivered), &shift);
    assert!(!fresh.enrichment.has_batch());
}

#[tokio::test(start_paused = true)]
async fn a_task_outage_limits_background_work_but_a_stop_can_restore_it() {
    use crate::backend::map::retry::Lane;
    use dispatch_core::Error;
    use routes::Failure;

    let (lists, _) = fleet(55);
    let drivers = shape::drivers(&lists).0;
    let shift = ShiftCache::default();
    let gate = &shift.protection.tasks;
    let mut calls = 0;
    for _ in 0..120 {
        while let Some(driver) =
            gate.next_batch(drivers.iter().filter(|d| d.enrichment.due(d.readiness)))
        {
            let result = gate
                .request(
                    &driver.enrichment,
                    Some(Lane::Background),
                    50,
                    false,
                    async {
                        calls += 1;
                        Err::<(), _>(Failure::Unavailable(Error::new(
                            "provider_unavailable",
                            502,
                        )))
                    },
                )
                .await;
            if matches!(result, Err(Failure::Stopped(_))) {
                break;
            }
            driver.enrichment.defer();
        }
        tokio::time::advance(Duration::from_secs(30)).await;
    }
    assert_eq!(calls, 35);
    assert!(gate.next_batch(drivers.iter()).is_none());
    let first: HashMap<_, _> = gate.counts().into_iter().collect();
    assert_eq!(first["task_batches_failed"], 35);
    gate.request(&drivers[0].enrichment, Some(Lane::Stop), 1, false, async {
        Ok(())
    })
    .await
    .unwrap();
    assert!(gate.next_batch(drivers.iter()).is_some());
    let recovered: HashMap<_, _> = gate.counts().into_iter().collect();
    assert_eq!(recovered["task_loads_recovered"], 1);
    assert_eq!(recovered["task_batches_failed"], 0);
}

#[tokio::test(start_paused = true)]
async fn slow_failed_itineraries_leave_a_turn_for_untried_routes_across_polls() {
    let shift = ShiftCache::default();
    let (mut lists, mut detail) = fleet(6);
    for n in 0..5 {
        lists.summaries["itinerarySummaries"][n]["packageSummary"]["MISSING"] = json!(1);
    }
    lists.summaries["itinerarySummaries"][5]["packageSummary"]["MISSING"] = json!(0);
    lists.summaries["itinerarySummaries"][5]["stopProgress"]["completed"] = json!(0);
    let drivers = shape::drivers(&lists).0;
    let mut index = Index::default();
    for n in 0..5 {
        let Some(Work::Read(driver, _)) = index.work(&drivers, None, Some(&shift)) else {
            panic!("expected an itinerary");
        };
        assert_eq!(driver.id(), format!("route-{n}"));
        // No projection is saved for an invalid reply.
        tokio::time::advance(Duration::from_secs(4) + SPACING).await;
    }
    let old = drivers.iter().map(|d| (d.id(), d)).collect();
    let mut next = Index::default();
    next.inherit(&mut index, &drivers, &old);
    for poll in [&mut index, &mut next] {
        let Some(Work::Read(driver, _)) = poll.work(&drivers, None, Some(&shift)) else {
            panic!("untried route must get a turn");
        };
        assert_eq!(driver.id(), "route-5");
        detail.id = driver.id().into();
        poll.remember(&detail, driver.shown.assignment_at);
    }
    let Some(Work::Totes(driver)) = next.work(&drivers, None, Some(&shift)) else {
        panic!("totes on the healthy route must get a turn before retries");
    };
    assert_eq!(driver.id(), "route-5");
    driver.enrichment.complete();
    assert!(index.work(&drivers, None, Some(&shift)).is_none());
    let Some(Work::Read(driver, _)) = next.work(&drivers, None, Some(&shift)) else {
        panic!("retry due in next poll");
    };
    assert_eq!(driver.id(), "route-0");

    // Another failed retry must also leave room for a healthy refresh.
    tokio::time::advance(RECHECK).await;
    let mut later = Index::default();
    later.inherit(&mut next, &drivers, &old);
    for id in ["route-5", "route-1"] {
        let Some(Work::Read(driver, _)) = later.work(&drivers, None, Some(&shift)) else {
            panic!("expected {id} to get a turn");
        };
        assert_eq!(driver.id(), id);
        detail.id = id.into();
        later.remember(&detail, driver.shown.assignment_at);
    }
}

#[tokio::test(start_paused = true)]
async fn recovery_and_totes_get_turns_even_when_refreshes_never_run_out() {
    let (lists, mut detail) = fleet(73);
    let mut drivers = shape::drivers(&lists).0;
    let old = drivers.iter().map(|d| (d.id(), d)).collect();
    let shift = ShiftCache::default();
    let mut index = Index::default();
    // Twelve reads per minute. One sweep outlasts the five-minute recheck,
    // so routine refreshes are already due when the first sweep finishes.
    for attempt in 0..146 {
        if attempt > 0 && attempt % 12 == 0 {
            let mut next = Index::default();
            next.inherit(&mut index, &drivers, &old);
            index = next;
        }
        let Some(Work::Read(driver, Demand::Scheduled)) = index.work(&drivers, None, Some(&shift))
        else {
            panic!("expected a scheduled read at attempt {attempt}");
        };
        tokio::time::advance(Duration::from_millis(4500)).await;
        if attempt == 0 {
            assert_eq!(driver.id(), "route-72"); // One invalid reply.
        } else {
            detail.id = driver.id().into();
            index.remember(&detail, driver.shown.assignment_at);
            if index.routes.len() == 73 {
                break;
            }
        }
        tokio::time::advance(SPACING).await;
    }
    assert_eq!(index.routes.len(), 73, "incomplete after two sweeps");

    // The backlog is still there when a parcel needs tote capture.
    drivers[0].shown.completed = 0;
    let Some(Work::Read(driver, _)) = index.work(&drivers, None, Some(&shift)) else {
        panic!("expected a refresh after recovery");
    };
    detail.id = driver.id().into();
    index.remember(&detail, driver.shown.assignment_at);
    assert!(index.candidate(&drivers, Instant::now(), false).is_some());
    assert!(
        matches!(index.work(&drivers, None, Some(&shift)), Some(Work::Totes(d)) if d.id() == "route-0")
    );
}

#[tokio::test(start_paused = true)]
async fn a_sweep_longer_than_expiry_reaches_every_load_and_gives_totes_a_turn() {
    let (mut lists, mut detail) = fleet(144);
    lists.summaries["itinerarySummaries"][143]["packageSummary"]["MISSING"] = json!(0);
    lists.summaries["itinerarySummaries"][0]["stopProgress"]["completed"] = json!(0);
    let drivers = shape::drivers(&lists).0;
    let old = drivers.iter().map(|d| (d.id(), d)).collect();
    let shift = ShiftCache::default();
    let mut index = Index::default();
    let mut seen = std::collections::HashSet::new();
    // At twelve successful reads per minute, the first results expire
    // before the last minute of this sweep.
    for minute in 0..12 {
        if minute > 0 {
            let mut next = Index::default();
            next.inherit(&mut index, &drivers, &old);
            index = next;
        }
        for _ in 0..12 {
            let Some(Work::Read(driver, _)) = index.work(&drivers, None, Some(&shift)) else {
                panic!("expected an untried route");
            };
            seen.insert(driver.id());
            tokio::time::advance(Duration::from_millis(4500)).await;
            detail.id = driver.id().into();
            index.remember(&detail, driver.shown.assignment_at);
            if driver.id() == "route-0" {
                driver.enrichment.remember(
                    Some("document".into()),
                    vec![shape::StopTaskRef {
                        parcel_id: "parcel".into(),
                        query: Some(routes::TaskDetailQuery {
                            tr_id: "parcel".into(),
                            task_type: "DROP_OFF".into(),
                        }),
                        tracking: None,
                        delivered: false,
                    }],
                    driver.readiness,
                    &shift,
                );
            }
            tokio::time::advance(SPACING).await;
        }
    }
    assert_eq!(seen.len(), 144);
    let mut next = Index::default();
    next.inherit(&mut index, &drivers, &old);
    assert_eq!(next.routes.len(), 120);
    assert!(!next.routes.contains_key("route-0"));
    let Some(Work::Totes(driver)) = next.work(&drivers, None, Some(&shift)) else {
        panic!("expected a tote turn before reloading expired routes");
    };
    assert_eq!(driver.id(), "route-0");
    driver.enrichment.complete();
    let Some(Work::Read(driver, _)) = next.work(&drivers, None, Some(&shift)) else {
        panic!("expected the oldest expired route");
    };
    assert_eq!(driver.id(), "route-0");
}

#[tokio::test(start_paused = true)]
async fn changed_exceptions_are_refreshed_before_older_progress() {
    let shift = ShiftCache::default();
    let (mut lists, mut detail) = fleet(3);
    let drivers = shape::drivers(&lists).0;
    let mut index = Index::default();
    for n in [0, 2, 1] {
        if n == 1 {
            tokio::time::advance(IDLE_PROGRESS).await;
        }
        detail.id = drivers[n].id().into();
        index.remember(&detail, drivers[n].shown.assignment_at);
    }
    tokio::time::advance(CHANGED).await;
    let old: HashMap<_, _> = drivers.iter().map(|d| (d.id(), d)).collect();
    let rows = &mut lists.summaries["itinerarySummaries"];
    rows[0]["packageSummary"]["DELIVERED"] = json!(1);
    rows[1]["packageSummary"]["MISSING"] = json!(1);
    rows[2]["packageSummary"]["DELIVERED"] = json!(1);
    let mut current = shape::drivers(&lists).0;
    for d in &mut current {
        d.inherit_enrichment(old[d.id()]);
    }
    let mut next = Index::default();
    next.inherit(&mut index, &current, &old);
    for id in ["route-1", "route-2", "route-0"] {
        let Some(Work::Read(driver, _)) = next.work(&current, None, Some(&shift)) else {
            panic!("missing refresh for {id}");
        };
        assert_eq!(driver.id(), id);
        detail.id = id.into();
        next.remember(&detail, driver.shown.assignment_at);
    }
}

#[tokio::test(start_paused = true)]
async fn a_scheduled_fleet_is_ready_before_the_first_view_and_rechecks_changed_loads() {
    let shift = ShiftCache::default();
    let (mut lists, mut detail) = fleet(73);
    let lists = &mut lists;
    let drivers = shape::drivers(lists).0;
    detail.stops = vec![detail.stops[0].clone(); 139];
    let mut index = Index::default();
    // Two routes were already opened. No dispatcher has opened either fleet tab.
    for d in &drivers[..2] {
        detail.id = d.id().into();
        index.remember(&detail, d.shown.assignment_at);
    }
    assert!(index.work(&drivers, None, None).is_none(), "unscheduled");
    for read in 0..71 {
        let Some(Work::Read(d, Demand::Scheduled)) = index.work(&drivers, None, Some(&shift))
        else {
            panic!("missing scheduled read {read}");
        };
        if read == 0 {
            assert_eq!(d.id(), "route-72", "reported issues first");
        }
        detail.id = d.id().into();
        index.remember(&detail, d.shown.assignment_at);
        if read == 0 {
            let until = Instant::now() + SPACING;
            assert!(
                matches!(index.work(&drivers, Some(until), Some(&shift)), Some(Work::Wait(at)) if at == until)
            );
        }
        tokio::time::advance(SPACING).await;
    }
    assert_eq!(index.routes.len(), 73);
    assert_eq!(index.counts, [0, 0, 73 * 139]);
    assert!(index.work(&drivers, None, Some(&shift)).is_none());
    assert!(index.candidate(&drivers, Instant::now(), true).is_none());

    let old: HashMap<_, _> = drivers.iter().map(|d| (d.id(), d)).collect();
    lists.summaries["itinerarySummaries"][0]["packageSummary"]["MISSING"] = json!(1);
    lists.summaries["itinerarySummaries"][1]["totalPackages"] = json!(5);
    lists.summaries["itinerarySummaries"][2]["transporterId"] = json!("replacement");
    lists.summaries["itinerarySummaries"][3]["packageSummary"]["DELIVERED"] = json!(9);
    let mut next = shape::drivers(lists).0;
    for d in &mut next {
        let before = old[d.id()];
        if before.transporter == d.transporter {
            d.inherit_enrichment(before);
        }
    }
    let mut refreshed = Index::default();
    refreshed.inherit(&mut index, &next, &old);
    assert_eq!(refreshed.routes.len(), 71);
    for _ in 0..2 {
        let Some(Work::Read(d, Demand::Scheduled)) = refreshed.work(&next, None, Some(&shift))
        else {
            panic!("changed load not scheduled");
        };
        assert!(matches!(d.id(), "route-1" | "route-2"));
        detail.id = d.id().into();
        refreshed.remember(&detail, d.shown.assignment_at);
    }
    assert_eq!(
        refreshed
            .candidate(&next, Instant::now(), false)
            .unwrap()
            .id(),
        "route-0"
    );
    // The previous poll's in-flight read arrives after the new missing package
    // was reported. It must not suppress the next changed-route check.
    detail.id = "route-0".into();
    refreshed.forward(&detail, old["route-0"], &next[0]);
    // A changed issue count is urgent, ordinary delivery progress can wait while idle.
    assert!(refreshed.candidate(&next, Instant::now(), false).is_none());
    assert_eq!(
        refreshed
            .candidate(&next, Instant::now(), true)
            .map(Driver::id),
        Some("route-3")
    );
    detail.id = "route-3".into();
    refreshed.remember(&detail, next[3].shown.assignment_at);
    tokio::time::advance(CHANGED).await;
    assert_eq!(
        refreshed
            .candidate(&next, Instant::now(), true)
            .map(Driver::id),
        Some("route-0")
    );
    tokio::time::advance(EXPIRE).await;
    let mut expired = Index::default();
    expired.inherit(&mut index, &next, &old);
    assert!(expired.routes.is_empty());
}

#[test]
fn sparse_delivery_edits_require_the_right_row_version_and_fall_back_losslessly() {
    let (_, mut detail) = fleet(1);
    let mut index = Index::default();
    let mut stop = detail.stops.remove(0);
    for p in &mut stop.packages {
        p.exception = None;
        p.reason = None;
        p.status = "left";
        p.task = Some("DROP_OFF".into());
    }
    detail.stops = (0..160)
        .map(|i| LiveStop {
            id: format!("stop-{i}"),
            number: i + 1,
            ..stop.clone()
        })
        .collect();
    index.remember(&detail, 20);
    let base = index.snapshot(1, "all", None, true, false).unwrap();
    let since = format!("points:{}", base.cursor);
    for p in &mut detail.stops[56].packages {
        p.status = "delivered";
    }
    index.remember(&detail, 20);
    let update = index.snapshot(2, "all", Some(&since), true, false).unwrap();
    assert_eq!(update.base.as_deref(), Some(base.cursor.as_str()));
    let patch = json!(update);
    assert_eq!(patch["routes"], json!([]));
    assert_eq!(
        patch["edits"],
        json!([[detail.id, 20, [[56, "stop-56", "completed"]]]])
    );
    let legacy = index
        .snapshot(2, "all", Some(&base.cursor), true, false)
        .unwrap();
    let full = json!(legacy);
    assert_eq!(full["routes"][0]["stops"][56]["state"], "completed");
    assert!(patch.to_string().len() * 10 < full.to_string().len());
    for p in &mut detail.stops[57].packages {
        p.status = "delivered";
    }
    index.remember(&detail, 20);
    let late = index.snapshot(3, "all", Some(&since), true, false).unwrap();
    assert!(late.edits.is_none());
    assert_eq!(
        late.routes.as_ref().unwrap()[0].stops[57].state,
        "completed"
    );
    detail.stops.swap(3, 5);
    index.remember(&detail, 20);
    let changed = index
        .snapshot(
            4,
            "all",
            Some(&format!("points:{}", late.cursor)),
            true,
            false,
        )
        .unwrap();
    assert!(changed.edits.is_none());
    assert_eq!(changed.routes.unwrap()[0].stops[3].id, "stop-5");
}

// Compare the previous wire path (serializing each route for each viewer) with
// immutable row reuse. Enforce identity on CI, report timing only on request.
#[test]
fn viewers_share_encoded_rows_without_changing_route_json() {
    let (_, mut detail) = fleet(1);
    let stop = detail.stops.remove(0);
    detail.stops = (0..150)
        .map(|i| LiveStop {
            id: format!("{i:032x}"),
            number: i + 1,
            address: Some(format!("{} Example Avenue", i + 1)),
            position: Some(crate::api::types::LivePoint {
                latitude: 34.0 + i as f64 * 0.0001,
                longitude: -118.1,
            }),
            ..stop.clone()
        })
        .collect();
    for s in &mut detail.stops {
        for p in &mut s.packages {
            p.exception = None;
        }
    }
    let measure = std::env::var_os("DISPATCH_FLEET_BENCH").is_some();
    let sizes: &[usize] = if measure { &[75, 150, 400] } else { &[3] };
    for &size in sizes {
        let mut index = Index::default();
        for n in 0..size {
            detail.id = format!("route-{n}");
            index.remember(&detail, 1);
        }
        let map = index.snapshot(1, "all", None, true, false).unwrap();
        let rows = map.routes.unwrap();
        let plain = rows.iter().map(|r| &***r).collect::<Vec<_>>();
        let body = serde_json::to_vec(&plain).unwrap();
        let index = std::sync::Mutex::new(index);
        let batch = |viewers: usize, reuse: bool| {
            let gate = std::sync::Barrier::new(viewers + 1);
            let encode = || {
                gate.wait();
                let served = index
                    .lock()
                    .unwrap()
                    .snapshot(1, "all", None, true, false)
                    .unwrap()
                    .routes
                    .unwrap();
                let response = if reuse {
                    serde_json::to_vec(&served)
                } else {
                    let uncached = served.iter().map(|r| &***r).collect::<Vec<_>>();
                    serde_json::to_vec(&uncached)
                }
                .unwrap();
                assert!(response == body);
            };
            std::thread::scope(|pool| {
                let workers = (0..viewers).map(|_| pool.spawn(encode)).collect::<Vec<_>>();
                let start = std::time::Instant::now();
                gate.wait();
                for worker in workers {
                    worker.join().unwrap();
                }
                start.elapsed()
            })
        };
        let cold = batch(if measure { 25 } else { 2 }, true);
        for &viewers in if measure { &[1, 5, 25][..] } else { &[2][..] } {
            let before = batch(viewers, false);
            let after = batch(viewers, true);
            if measure {
                eprintln!(
                    "map rows={size} viewers={viewers} bytes={} cold25={cold:?} uncached={before:?} reused={after:?}",
                    body.len()
                );
            }
        }
    }
}

fn popup_tasks(stop: &LiveStop) -> Arc<super::super::RouteTaskIndex> {
    Arc::new(super::super::RouteTaskIndex {
        rms_route_id: None,
        stops: HashMap::from([(
            stop.id.clone(),
            stop.packages
                .iter()
                .map(|p| shape::StopTaskRef {
                    parcel_id: p.id.clone(),
                    query: None,
                    tracking: p.tracking.clone(),
                    delivered: p.status == "delivered",
                })
                .collect(),
        )]),
    })
}

#[test]
fn popup_distinguishes_loadout_from_customer_pickup() {
    let (_, mut detail) = fleet(1);
    let stop = &mut detail.stops[0];
    for (parcel, task) in stop.packages.iter_mut().zip(["DROP_OFF", "PICK_UP"]) {
        parcel.status = "picked_up";
        parcel.exception = None;
        parcel.task = Some(task.into());
    }
    let tasks = popup_tasks(stop);
    let facts = Index::default().remember(&detail, 1).unwrap();
    let current = super::super::popup::CurrentRoute::new(tasks, &detail, Some(facts.clone()));
    let rows = current
        .packages(&facts, 0, &detail.stops[0].id, &ShiftCache::default())
        .unwrap();
    assert_eq!([rows[0].status, rows[1].status], ["left", "picked_up"]);
}

#[test]
fn popup_times_a_mixed_stop_by_delivery_and_a_pickup_only_stop_by_pickup() {
    let (_, mut detail) = fleet(1);
    let [drop_off, pickup] = detail.stops[0].packages.as_mut_slice() else {
        panic!("expected mixed stop")
    };
    drop_off.task = Some("DROP_OFF".into());
    drop_off.executed_at = Some(100);
    pickup.task = Some("PICK_UP".into());
    pickup.status = "picked_up";
    pickup.exception = None;
    pickup.executed_at = Some(200);
    let mut index = Index::default();
    let mixed = index.remember(&detail, 1).unwrap();
    assert_eq!(mixed[0].executed_at, Some(100));
    detail.stops[0].packages.remove(0);
    let pickup = index.remember(&detail, 1).unwrap();
    assert_eq!(pickup[0].executed_at, Some(200));
}

#[test]
fn popup_separates_doors_and_requires_the_exact_read_even_when_the_map_is_unchanged() {
    use super::super::popup::CurrentRoute;
    let (_, mut detail) = fleet(1);
    let stop = &mut detail.stops[0];
    for (i, parcel) in stop.packages.iter_mut().enumerate() {
        parcel.address_id = Some(format!("door-{i}"));
        parcel.address = Some("One Main".into());
    }
    let id = stop.id.clone();
    let tasks = popup_tasks(stop);
    let mut index = Index::default();
    let facts = index.remember(&detail, 1).unwrap();
    let current = CurrentRoute::new(tasks, &detail, Some(facts.clone()));
    let shift = ShiftCache::default();
    let rows = current.packages(&facts, 0, &id, &shift).unwrap();
    assert_eq!(facts[0].locations, 2);
    assert_eq!(rows[0].location.as_deref(), Some("1 · One Main"));
    assert_eq!(rows[1].location.as_deref(), Some("2 · One Main"));
    let revision = index.revision;
    detail.stops[0].packages[1].address_id = Some("door-0".into());
    let next = index.remember(&detail, 1).unwrap();
    assert_eq!(index.revision, revision);
    assert_eq!(next[0].locations, 1);
    assert!(current.packages(&next, 0, &id, &shift).is_none());
}

#[test]
fn popup_uses_each_delivery_point_and_only_the_failed_tasks_attempt_time() {
    use crate::api::types::LivePoint;
    let (_, mut detail) = fleet(1);
    let stop = &mut detail.stops[0];
    let point = |north| {
        Some(LivePoint {
            latitude: 34.0 + north,
            longitude: -118.0,
        })
    };
    let [delivered, issue] = stop.packages.as_mut_slice() else {
        panic!("expected mixed stop")
    };
    delivered.executed_at = Some(200);
    delivered.planned_position = point(0.0);
    delivered.position = point(0.0001);
    issue.planned_position = point(0.1);
    issue.position = point(0.1004);
    issue.animal = true;
    issue.executed_at = Some(100);
    let facts = super::super::popup::summary(stop, &super::point(stop));
    assert_eq!(facts.executed_at, Some(100));
    assert!(facts.animal);
    assert!((145.0..147.0).contains(&facts.feet.unwrap()));

    // No attempt scan on a missing parcel. A pickup and the delivery on this
    // stop cannot supply its missing timestamp.
    stop.packages[1].executed_at = None;
    stop.packages[1].position = None;
    stop.packages[0].task = Some("PICK_UP".into());
    let facts = super::super::popup::summary(stop, &super::point(stop));
    assert_eq!(facts.executed_at, None);
    assert_eq!(facts.feet, None);
}
