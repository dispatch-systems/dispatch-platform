use super::*;
use crate::backend::map::shape;
use dispatch_cortex::routes;
use serde_json::json;

#[tokio::test]
async fn a_scheduled_scan_prepares_both_tabs_with_no_viewer_or_duplicate_itineraries() {
    use crate::backend::{
        map::{Day, Publication, scan_routes},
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
    let native = routes::Native::new(&session).unwrap();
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
        let stops = answer.routes.unwrap().into_iter().flat_map(|r| r.stops);
        if view == "all" {
            assert_eq!(
                stops.count(),
                answer.left + answer.completed + answer.issues
            );
        } else {
            assert_eq!(stops.flat_map(|s| s.exceptions.unwrap()).count(), 1);
        }
    }

    // A replacement has pending tote work. If its itinerary fails validation,
    // falling through to tote capture must not repeat that same provider call.
    let mut lists = sample.lists;
    lists.finished_at += 1;
    let first = &mut lists.summaries["itinerarySummaries"][0];
    first["transporterId"] = json!("replacement");
    first["stopProgress"]["completed"] = json!(0);
    let (session, server) = stand_in_with(vec![key, itinerary(0)], |_| {}).await;
    let mut native = routes::Native::new(&session).unwrap();
    native.measure_into(&day.traffic);
    Publication::prepare(&reading, &day, &lists, revision, request, Some(&native)).publish(&dsp);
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
}

#[tokio::test(start_paused = true)]
async fn a_scheduled_fleet_is_ready_before_the_first_view_and_rechecks_changed_loads() {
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
    lists.summaries["itinerarySummaries"] = (0..73)
        .map(|n| {
            let mut row = template.clone();
            row["itineraryId"] = json!(format!("route-{n}"));
            row["transporterId"] = json!(format!("driver-{n}"));
            row["packageSummary"] = json!({"MISSING": u32::from(n == 72)});
            row
        })
        .collect::<serde_json::Value>();
    let drivers = shape::drivers(lists).0;
    let mut detail = shape::detail(sample.itineraries.pop().unwrap(), 1, &Default::default())
        .unwrap()
        .detail;
    detail.stops = vec![detail.stops[0].clone(); 139];
    let mut index = Index::default();
    // Two routes were already opened. No dispatcher has opened either fleet tab.
    for d in &drivers[..2] {
        detail.id = d.id().into();
        index.remember(&detail, d.shown.assignment_at);
    }
    assert!(index.work(&drivers, None, false).is_none(), "unscheduled");
    for read in 0..71 {
        let Some(Work::Read(d, Demand::Scheduled)) = index.work(&drivers, None, true) else {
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
                matches!(index.work(&drivers, Some(until), true), Some(Work::Wait(at)) if at == until)
            );
        }
        tokio::time::advance(SPACING).await;
    }
    assert_eq!(index.routes.len(), 73);
    assert_eq!(index.counts, [0, 0, 73 * 139]);
    assert!(index.work(&drivers, None, true).is_none());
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
    refreshed.inherit(&index, &next, &old);
    assert_eq!(refreshed.routes.len(), 71);
    for _ in 0..2 {
        let Some(Work::Read(d, Demand::Scheduled)) = refreshed.work(&next, None, true) else {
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
    expired.inherit(&index, &next, &old);
    assert!(expired.routes.is_empty());
}
