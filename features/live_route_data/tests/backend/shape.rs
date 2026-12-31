use super::*;
use dispatch_cortex::routes::Compressed;
use serde_json::json;

fn route_lists() -> Lists {
    Lists {
        scope: Scope {
            date: "2026-09-25".into(),
            station: "TST1".into(),
            provider: "co".into(),
            service_area_id: "area".into(),
            timezone: "America/Los_Angeles".into(),
        },
        started_at: 1,
        finished_at: 2,
        summaries: json!({"itinerarySummaries":[{
            "companyId":"co","itineraryId":"one","transporterId":"a","routeCode":"R1",
            "routes":[{"routeId":"r1","routeCode":"R1"}],
            "stopProgress":{"completed":69,"total":118},
            "plannedCompletedStops":96,"progressStatus":"BEHIND"
        }]}),
        route_summaries: json!({"rmsRouteSummaries":[{
            "companyId":"co","serviceAreaId":"area","localDate":[2026,9,25],
            "routeId":"r1","rmsRouteId":"other","routeCode":"R1",
            "transporters":[{"transporterId":"a","itineraryId":"one"}],
            "progressStatus":"AHEAD",
            "routeDeliveryProgress":{"completedStops":69,"plannedCompletedStops":62,"totalStops":118}
        }]}),
    }
}

#[test]
fn route_pace_tracks_the_route_plan_even_when_the_itinerary_says_behind() {
    let mut lists = route_lists();
    for (done, total, plan, status, gap) in [
        (69, 118, 62, "AHEAD", 7),
        (99, 140, 88, "AHEAD", 11),
        (40, 73, 48, "BEHIND", -8),
        (74, 117, 79, "AT_RISK", -5),
        (117, 140, 87, "AHEAD", 30),
        (118, 140, 87, "AHEAD", 31),
        (47, 109, 69, "BEHIND", -22),
        (47, 109, 70, "BEHIND", -23),
        (75, 118, 75, "ON_TIME", 0),
    ] {
        lists.summaries["itinerarySummaries"][0]["stopProgress"] =
            json!({"completed":done,"total":total});
        let route = &mut lists.route_summaries["rmsRouteSummaries"][0];
        route["progressStatus"] = json!(status);
        route["routeDeliveryProgress"] =
            json!({"completedStops":done,"plannedCompletedStops":plan,"totalStops":total});
        let (roster, _) = drivers(&lists);
        let pace = &roster[0].shown.primary;
        assert_eq!(pace.delta, Some(gap));
        assert_eq!(pace.pace.as_deref(), Some(status));
        assert_eq!(pace.planned, Some(plan));
    }
}

#[test]
fn a_completed_route_discards_its_last_active_risk_and_plan() {
    for status in ["COMPLETE", "COMPLETED"] {
        let mut lists = route_lists();
        let route = &mut lists.route_summaries["rmsRouteSummaries"][0];
        route["routeStatus"] = json!(status);
        route["progressStatus"] = json!("ON_TIME");
        let (roster, _) = drivers(&lists);
        let pace = &roster[0].shown.primary;
        assert_eq!(pace.pace.as_deref(), Some("COMPLETE"));
        assert_eq!((pace.delta, pace.planned), (None, None));
    }
}

#[test]
fn a_confirmed_route_without_risk_is_distinct_from_an_unconfirmed_assignment() {
    let mut lists = route_lists();
    let route = &mut lists.route_summaries["rmsRouteSummaries"][0];
    route["progressStatus"] = Value::Null;
    route["routeDeliveryProgress"] = Value::Null;
    let (roster, _) = drivers(&lists);
    let pace = &roster[0].shown.primary;
    assert_eq!(pace.pace.as_deref(), Some("UNKNOWN"));
    assert_eq!(pace.route.as_deref(), Some("R1"));
    assert_eq!((pace.delta, pace.planned), (None, None));
}

#[test]
fn helpers_share_the_route_gap_but_keep_their_own_counts_and_primary_route() {
    let mut lists = route_lists();
    lists.summaries["itinerarySummaries"]
        .as_array_mut()
        .unwrap()
        .push(json!({
            "companyId":"co","itineraryId":"two","transporterId":"b","routeCode":"R2",
            "routes":[{"routeId":"r1","routeCode":"R1"},{"routeId":"r2","routeCode":"R2"}],
            "stopProgress":{"completed":8,"total":8}
        }));
    let routes = lists.route_summaries["rmsRouteSummaries"]
        .as_array_mut()
        .unwrap();
    routes[0]["transporters"]
        .as_array_mut()
        .unwrap()
        .push(json!({"transporterId":"b","itineraryId":"two"}));
    routes.push(json!({
        "companyId":"co","serviceAreaId":"area","routeId":"r2","routeCode":"R2",
        "transporters":[{"transporterId":"b","itineraryId":"two"}],
        "progressStatus":"COMPLETE",
        "routeDeliveryProgress":{"completedStops":8,"plannedCompletedStops":6,"totalStops":8}
    }));
    let (roster, _) = drivers(&lists);
    let helper = &roster[1].shown;
    assert_eq!((helper.completed, helper.total), (8, 8));
    assert_eq!(helper.primary.route.as_deref(), Some("R2"));
    assert_eq!(helper.primary.pace.as_deref(), Some("COMPLETE"));
    assert_eq!((helper.primary.delta, helper.primary.planned), (None, None));
    assert_eq!(helper.assists.len(), 1);
    let shared = &helper.assists[0];
    assert_eq!(shared.route.as_deref(), Some("R1"));
    assert_eq!(shared.delta, roster[0].shown.primary.delta);
    assert_eq!(shared.delta, Some(7));
    assert_eq!(shared.planned, None);
}

#[test]
fn uncertain_or_changed_route_assignments_keep_the_driver_without_borrowing_a_plan() {
    for (key, value, duplicate) in [
        ("companyId", json!("other"), false),
        ("serviceAreaId", json!("elsewhere"), false),
        ("localDate", json!([2026, 9, 24]), false),
        ("routeId", json!("new"), false),
        ("routeCode", json!("R2"), false),
        (
            "transporters",
            json!([{"transporterId":"b","itineraryId":"one"}]),
            false,
        ),
        (
            "transporters",
            json!([{"transporterId":"a","itineraryId":"two"}]),
            false,
        ),
        ("routeId", json!("new"), true),
        ("routeCode", json!("R2"), true),
    ] {
        let mut lists = route_lists();
        let routes = lists.route_summaries["rmsRouteSummaries"]
            .as_array_mut()
            .unwrap();
        if duplicate {
            routes.push(routes[0].clone());
        }
        routes[0][key] = value;
        let (roster, _) = drivers(&lists);
        let driver = &roster[0].shown;
        assert_eq!(driver.primary.route.as_deref(), Some("R1"));
        assert!(
            driver.primary.pace.is_none() && driver.primary.delta.is_none(),
            "{key}"
        );
        assert!(driver.assists.is_empty());
    }
}

#[test]
fn incomplete_route_counts_keep_the_risk_without_filling_in_an_itinerary_gap() {
    let mut lists = route_lists();
    let route = &mut lists.route_summaries["rmsRouteSummaries"][0];
    route["routeDeliveryProgress"]["plannedCompletedStops"] = json!(null);
    let (roster, _) = drivers(&lists);
    let pace = &roster[0].shown.primary;
    assert_eq!(pace.pace.as_deref(), Some("AHEAD"));
    assert_eq!((pace.delta, pace.planned), (None, None));
}

#[test]
fn a_marked_package_remains_visible_with_its_delivery_and_not_the_station_return() {
    let capture = ItineraryCapture {
        id: "route".into(),
        transporter_id: "driver".into(),
        detail: Compressed::of_text(
            &json!({"itineraryDetails":{"stationAddressId":"depot","stops":[
                {"stopId":"door","sequenceNumber":1,"addressId":"home","tasks":[
                    {"taskId":"a","taskType":"DROP_OFF","taskState":"REATTEMPTABLE"},
                    {"taskId":"b","taskType":"DROP_OFF","taskState":"NOT_DELIVERED","taskStateContext":"OBJECT_MISSING"},
                    {"taskId":"c","taskType":"DROP_OFF","scannableId":"box","taskState":"BACK_TO_ORIGIN","taskStateContext":"DAMAGED"},
                    {"taskId":"d","taskType":"DROP_OFF","executionStatus":"ATTEMPTED","taskStateContext":"CUSTOMER_UNAVAILABLE"},
                    {"taskId":"e","taskType":"DROP_OFF","taskState":"DELIVERED","taskStateContext":"OBJECT_MISSING"},
                    {"taskId":"f","taskType":"DROP_OFF","taskState":"PICKED_UP"}
                ]},
                {"stopId":"station","sequenceNumber":2,"addressId":"depot","tasks":[
                    {"taskId":"r","taskType":"RETURN","scannableId":"box","taskState":"BACK_TO_ORIGIN","executionStatus":"COMPLETE"}
                ]}
            ]}}).to_string()
        ).unwrap(),
    };
    let stops = detail(capture, 1, &ShiftCache::default())
        .unwrap()
        .detail
        .stops;
    let marked: Vec<_> = stops
        .iter()
        .flat_map(|s| &s.packages)
        .filter(|p| p.status == "issue")
        .map(|p| p.id.as_str())
        .collect();
    assert_eq!(marked, ["a", "b", "c", "d"]);
    use LiveIssueKind::*;
    assert_eq!(
        stops
            .iter()
            .flat_map(|s| &s.packages)
            .filter_map(|p| p.exception)
            .collect::<Vec<_>>(),
        [Reattemptable, Missing, Returned, Other]
    );
}

#[test]
fn only_the_opening_dispatch_is_removed_and_its_bags_reach_the_customer_stops() {
    let pickup = json!({"stopId":"origin","sequenceNumber":1, "tasks":[
        {"taskId":"p1","taskType":"PICK_UP","scannableId":"a","containerName":"3318_GRN"},
        {"taskId":"p2","taskType":"PICK_UP","scannableId":"b","taskState":"MISSING"}
    ]});
    let delivery = json!({"stopId":"d","sequenceNumber":2,"tasks":[
        {"taskId":"d1","taskType":"DROP_OFF","scannableId":"a","taskState":"PICKED_UP"},
        {"taskId":"d2","taskType":"DROP_OFF","scannableId":"b"}
    ]});
    let later = json!({"stopId":"return","sequenceNumber":3,"tasks":[
        {"taskId":"r","taskType":"PICK_UP","scannableId":"c"}
    ]});
    let project = |start: Value| {
        let capture = ItineraryCapture {
            id: "route".into(),
            transporter_id: "driver".into(),
            detail: Compressed::of_text(
                &json!({"itineraryDetails":{"stops":[start, delivery, later]}}).to_string(),
            )
            .unwrap(),
        };
        detail(capture, 1, &ShiftCache::default())
            .unwrap()
            .detail
            .stops
    };
    let stops = project(pickup.clone());
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.id.as_str(), s.number))
            .collect::<Vec<_>>(),
        [("d", 1), ("return", 2)]
    );
    assert_eq!(stops[0].packages[0].tote.as_deref(), Some("3318_GRN"));

    let mut customer = pickup.clone();
    customer["tasks"][1]["scannableId"] = json!("unrelated");
    assert_eq!(project(customer.clone())[0].id, "origin");
    customer["dispatchStopFlag"] = json!(true);
    assert_eq!(project(customer.clone())[0].id, "d");
    customer["tasks"][0]["taskType"] = json!("DROP_OFF");
    assert_eq!(project(customer)[0].id, "origin");
}

#[test]
fn station_id_distinguishes_a_loadout_from_customer_issues_even_when_dispatch_is_false() {
    let project = |start: Value| {
        let capture = ItineraryCapture {
            id: "route".into(),
            transporter_id: "driver".into(),
            detail: Compressed::of_text(
                &json!({"itineraryDetails":{"stationAddressId":"depot","stops":[
                    start,
                    {"stopId":"door","sequenceNumber":2,"addressId":"home","tasks":[
                        {"taskId":"d","taskType":"DROP_OFF","scannableId":"a","taskState":"MISSING"}
                    ]},
                    {"stopId":"return","sequenceNumber":3,"addressId":"shop","tasks":[
                        {"taskId":"r","taskType":"PICK_UP","taskState":"PICKUP_FAILED"}
                    ]}
                ]}})
                .to_string(),
            )
            .unwrap(),
        };
        detail(capture, 1, &ShiftCache::default())
            .unwrap()
            .detail
            .stops
    };
    let mut start = json!({"stopId":"origin","sequenceNumber":1,"addressId":"depot",
    "dispatchStopFlag":false,"itineraryStopType":"PICK_UP","tasks":[
        {"taskId":"p","taskType":"PICK_UP","scannableId":"a","taskState":"MISSING"}
    ]});
    assert_eq!(project(start.clone())[0].id, "door");
    start["tasks"]
        .as_array_mut()
        .unwrap()
        .push(json!({"taskId":"placeholder","taskType":"UNKNOWN"}));
    let stops = project(start.clone());
    assert_eq!(
        stops
            .iter()
            .map(|s| (s.id.as_str(), s.number, s.packages[0].status))
            .collect::<Vec<_>>(),
        [("door", 1, "issue"), ("return", 2, "issue")]
    );
    start["tasks"][1]["taskType"] = json!("DROP_OFF");
    assert_eq!(project(start.clone())[0].id, "origin");
    start["tasks"].as_array_mut().unwrap().pop();
    for field in ["customerReturn", "customerReturnTaskFlag"] {
        let mut failed = start.clone();
        failed["tasks"][0][field] = json!(true);
        failed["tasks"][0]["taskState"] = json!("PICKUP_FAILED");
        let stops = project(failed);
        assert_eq!(stops[0].id, "origin", "{field}");
        assert_eq!(stops[0].packages[0].status, "issue");
    }
    start["customerReturnStopFlag"] = json!(true);
    assert_eq!(project(start.clone())[0].id, "origin");
    start["customerReturnStopFlag"] = json!(false);
    start["addressId"] = json!("shop");
    assert_eq!(project(start)[0].id, "origin");
}
