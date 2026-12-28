use super::*;
use crate::backend::map::shape;
use dispatch_cortex::routes;
use serde_json::json;

#[tokio::test(start_paused = true)]
async fn a_partial_fleet_fills_past_the_detail_limit_and_rechecks_only_changed_loads() {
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
    lists.summaries["itinerarySummaries"] = (0..69)
        .map(|n| {
            let mut row = template.clone();
            row["itineraryId"] = json!(format!("route-{n}"));
            row["transporterId"] = json!(format!("driver-{n}"));
            row
        })
        .collect::<serde_json::Value>();
    let drivers = shape::drivers(lists).0;
    let mut detail = shape::detail(sample.itineraries.pop().unwrap(), 1, &Default::default())
        .unwrap()
        .detail;
    detail.stops = vec![detail.stops[0].clone(); 139];
    let mut index = Index::default();
    detail.id = drivers[0].id().into();
    index.remember(&detail, drivers[0].shown.assignment_at);
    assert!(index.work(&drivers, None).is_none(), "no viewer");
    for _ in 1..69 {
        let d = index.candidate(&drivers, Instant::now()).unwrap();
        detail.id = d.id().into();
        index.remember(&detail, d.shown.assignment_at);
        tokio::time::advance(SPACING).await;
    }
    assert_eq!(index.routes.len(), 69);
    assert_eq!(index.counts, [0, 0, 69 * 139]);
    assert!(index.candidate(&drivers, Instant::now()).is_none());

    let old: HashMap<_, _> = drivers.iter().map(|d| (d.id(), d)).collect();
    lists.summaries["itinerarySummaries"][0]["packageSummary"]["MISSING"] = json!(1);
    lists.summaries["itinerarySummaries"][1]["totalPackages"] = json!(5);
    lists.summaries["itinerarySummaries"][2]["transporterId"] = json!("replacement");
    let mut next = shape::drivers(lists).0;
    for d in &mut next {
        let before = old[d.id()];
        if before.transporter == d.transporter {
            d.inherit_enrichment(before);
        }
    }
    let mut refreshed = Index::default();
    refreshed.inherit(&index, &next, &old);
    assert_eq!(refreshed.routes.len(), 67);
    for _ in 0..2 {
        let d = refreshed.candidate(&next, Instant::now()).unwrap();
        assert!(matches!(d.id(), "route-1" | "route-2"));
        detail.id = d.id().into();
        refreshed.remember(&detail, d.shown.assignment_at);
    }
    assert_eq!(
        refreshed.candidate(&next, Instant::now()).unwrap().id(),
        "route-0"
    );
    // The previous poll's in-flight read arrives after the new missing package
    // was reported. It must not suppress the next changed-route check.
    detail.id = "route-0".into();
    refreshed.forward(&detail, old["route-0"], &next[0]);
    tokio::time::advance(CHANGED).await;
    assert_eq!(
        refreshed.candidate(&next, Instant::now()).map(Driver::id),
        Some("route-0")
    );
    tokio::time::advance(EXPIRE).await;
    let mut expired = Index::default();
    expired.inherit(&index, &next, &old);
    assert!(expired.routes.is_empty());
}
