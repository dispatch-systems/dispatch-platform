use super::*;
use serde_json::json;

#[test]
fn partial_batches_never_move_drivers_backwards_or_keep_an_expired_marker() {
    let now = 1_800_000_000_000_i64;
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
    let lists = source::fixture(&request).unwrap().lists;
    let drivers = shape::drivers(&lists);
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
