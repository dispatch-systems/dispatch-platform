use super::*;
use crate::api::types::LiveStop;

#[test]
fn only_time_changes_are_compact_and_reordering_forces_a_snapshot() {
    let before = LiveRouteDetail {
        cursor: "first".into(),
        id: "route".into(),
        updated_at: Some(1),
        stops: (0..3)
            .map(|number| LiveStop {
                id: format!("stop-{number}"),
                number,
                address: None,
                position: None,
                planned_at: None,
                expected_at: Some(1),
                packages: vec![],
            })
            .collect(),
    };
    let mut next = before.clone();
    next.stops[0].expected_at = None;
    next.stops[1].address = Some("Changed".into());
    let update = changes(&before, &next).unwrap();
    assert_eq!(update.estimates, [(0, None)]);
    assert_eq!(update.changes.len(), 1);
    assert_eq!(update.changes[0].0, 1);
    assert_eq!(update.changes[0].1.address.as_deref(), Some("Changed"));
    next.stops.swap(1, 2);
    assert!(changes(&before, &next).is_none());
    let mut comparison = Comparison::default();
    let mut reordered = before.clone();
    reordered.stops[0].expected_at = Some(42);
    let original = reordered.clone();
    reordered.stops.swap(0, 1);
    comparison.classify(&original, &reordered);
    assert!(comparison.routing && !comparison.eta);
}

fn snapshot(id: usize, opened: bool) -> Snapshot {
    Snapshot {
        detail: Arc::new(LiveRouteDetail {
            id: id.to_string(),
            cursor: format!("version-{id}"),
            updated_at: Some(1),
            stops: vec![],
        }),
        tasks: Arc::new(RouteTaskIndex {
            rms_route_id: Some("original".into()),
            stops: HashMap::new(),
        }),
        opened,
        simulated_skip: false,
    }
}

#[test]
fn a_background_scan_cannot_evict_interactive_hits_or_grow_the_cache() {
    let mut cache = Details::default();
    cache.insert(snapshot(0, false));
    let selected = cache.open("0").unwrap();
    for id in 1..55 {
        cache.insert(snapshot(id, false));
    }
    assert!(Arc::ptr_eq(&selected, &cache.open("0").unwrap()));
    assert!(cache.open("1").is_none());
    assert!(cache.open("54").is_some());
    for id in 100..100 + CACHED_ROUTES {
        cache.insert(snapshot(id, true));
    }
    cache.insert(snapshot(55, false));
    assert!(cache.open("55").is_none());
    assert!(cache.open("100").is_some());
    cache.insert(snapshot(200, true));
    assert!(cache.open("101").is_none());
    assert_eq!(cache.0.len(), CACHED_ROUTES);
}

#[test]
fn only_a_continuing_view_can_simulate_a_skip_and_a_document_change_counts_as_a_miss() {
    let mut baseline = Baseline {
        previous: snapshot(1, true),
        candidate: true,
        expanded: true,
    };
    let mut next = snapshot(1, true);
    let refresh = Read::Opened(Some("version-1"));
    for read in [
        Read::Background,
        Read::Opened(None),
        Read::Opened(Some("older")),
    ] {
        assert!(!baseline.compare(read, &next).skip);
    }
    Arc::get_mut(&mut next.tasks).unwrap().rms_route_id = Some("replacement".into());
    let result = baseline.compare(refresh, &next);
    assert!(result.identical && result.skip && result.routing);
    let cache = super::super::ShiftCache::default();
    cache.compared(result);
    let stats: HashMap<_, _> = cache.health().into_iter().collect();
    assert_eq!(stats["detail_would_miss"], 1);
    assert_eq!(stats["detail_changed_routing"], 1);
    baseline.previous.simulated_skip = true;
    assert!(!baseline.compare(refresh, &next).skip);
    baseline.previous.simulated_skip = false;
    baseline.expanded = false;
    assert!(!baseline.compare(refresh, &next).skip);
}

#[test]
fn a_replaced_task_reference_counts_even_when_stop_counts_and_labels_match() {
    use super::super::shape::StopTaskRef;
    use dispatch_cortex::routes::TaskDetailQuery;
    let index = |tr_id: &str| RouteTaskIndex {
        rms_route_id: Some("route".into()),
        stops: HashMap::from([(
            "same".into(),
            vec![StopTaskRef {
                parcel_id: "parcel".into(),
                query: Some(TaskDetailQuery {
                    task_type: "DROP_OFF".into(),
                    tr_id: tr_id.into(),
                }),
                tracking: Some("tracking".into()),
                delivered: false,
            }],
        )]),
    };
    assert!(index("a").same_membership(&index("a")));
    assert!(!index("a").same_membership(&index("b")));
}
