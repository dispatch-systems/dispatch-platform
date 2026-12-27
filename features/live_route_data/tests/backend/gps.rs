use super::*;
use serde_json::json;

fn lists() -> source::Lists {
    let request = source::Request {
        collection: source::Collection::Routes,
        mode: source::Mode::Snapshot,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: Some("area-1".into()),
        provider: Some("company-1".into()),
    };
    source::fixture(&request).unwrap().lists
}

#[test]
fn partial_batches_never_move_drivers_backwards_or_keep_an_expired_marker() {
    let now = 1_800_000_000_000_i64;
    let lists = lists();
    let mut drivers = shape::drivers(&lists);
    for d in &mut drivers {
        d.shown.position = LivePoint::at(45.0, -120.0);
    }
    drivers[1].shown.position_at = Some(now - LIFETIME_MS);
    let mut initial = Positions::initial(&mut drivers, now);
    assert_eq!(initial.samples.len(), 1);
    assert!(!initial.samples["itinerary-1"].reported);
    initial.expire(now + LIFETIME_MS);
    assert!(initial.samples.is_empty());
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
    let sent = shape::drivers(&lists);
    let mut active = shape::drivers(&lists);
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
    let original = shape::drivers(&lists);
    let next = |lists: &source::Lists| {
        let mut drivers = shape::drivers(lists);
        let mut driver = drivers.remove(0);
        driver.inherit_enrichment(&original[0]);
        driver
    };
    original[0].enrichment.complete();
    let row = &mut lists.summaries["itinerarySummaries"][0];
    row["packageSummary"]["DELIVERED"] = json!(1);
    row["stopProgress"]["total"] = json!(1);
    assert!(!next(&lists).enrichment.due());
    lists.summaries["itinerarySummaries"][0]["totalPackages"] = json!(3);
    let changed = next(&lists);
    original[0].enrichment.complete();
    assert!(changed.enrichment.due());
    lists.summaries["itinerarySummaries"][0]["totalPackages"] = json!(2);
    lists.summaries["itinerarySummaries"][0]["rescueActions"] = json!([{"action":"RECEIVE"}]);
    assert!(next(&lists).enrichment.due());
    assert!(original[0].enrichment.reopen());
    assert!(original[0].enrichment.due());
}
