use super::*;

#[tokio::test(start_paused = true)]
async fn omitted_tasks_cool_down_then_retry_without_leaking_notes_between_pickup_and_delivery() {
    let cache = ShiftCache::default();
    let task = |kind: &str| StopTaskRef {
        parcel_id: kind.into(),
        query: Some(TaskDetailQuery {
            tr_id: "parcel".into(),
            task_type: kind.into(),
        }),
        tracking: Some("tracking".into()),
        delivered: false,
    };
    let tasks = [task("DROP_OFF"), task("PICK_UP")];
    let load = Enrichment::default();
    load.remember(
        Some("document".into()),
        tasks.to_vec(),
        Readiness::default(),
        &cache,
    );
    let requested = cache.missing_queries(&tasks);
    assert_eq!(requested.len(), 2);
    let returned = TaskDetail {
        tr_id: "parcel".into(),
        bag: Some("Red 1".into()),
        access_codes: vec!["private".into()],
        ..Default::default()
    };
    let tracking = HashMap::from([("parcel", "tracking")]);
    assert!(cache.record_details(&requested[..1], std::slice::from_ref(&returned), &tracking));
    assert!(!cache.record_details(&requested[1..], &[], &tracking));
    assert!(cache.missing_queries(&tasks).is_empty());
    assert!(!cache.confirmed(&tasks));
    let partial = cache.stop_details("stop", &tasks);
    assert_eq!(partial.parcels.len(), 1);
    assert_eq!(partial.retry_after_ms, Some(30_000));
    assert_eq!(partial.parcels[0].id, "DROP_OFF");
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    // A new poll has no stop index, but this load still knows its unfinished batch.
    let (document, work) = load.remaining(&cache).unwrap();
    assert_eq!(document, "document");
    assert_eq!(work.len(), 1);
    let retry = cache.missing_queries(&work);
    assert_eq!(retry, cache.missing_queries(&tasks));
    assert_eq!(retry, requested[1..]);
    assert!(!cache.record_details(&retry, &[returned.clone(), returned], &tracking));
    assert!(cache.record_details(
        &retry,
        &[TaskDetail {
            tr_id: "parcel".into(),
            ..Default::default()
        }],
        &tracking
    ));
    assert!(cache.confirmed(&tasks));
    let counts: HashMap<_, _> = cache.health().into_iter().collect();
    assert_eq!(counts["tasks_requested"], 4);
    assert_eq!(counts["tasks_omitted"], 2);
    assert_eq!(counts["tasks_recovered"], 1);
    assert_eq!(counts["tasks_without_tote"], 0);
    assert!(cache.health().iter().all(|(_, value)| *value == 0));
    let complete = cache.stop_details("stop", &tasks);
    assert_eq!(complete.parcels.len(), 2);
    assert_eq!(complete.retry_after_ms, None);
    assert!(complete.parcels[1].access_codes.is_empty());
    assert_eq!(complete.parcels[1].tote.as_deref(), Some("Red 1"));
}

#[test]
fn a_full_shift_still_returns_the_requested_notes_without_growing() {
    let cache = ShiftCache::default();
    let make = |tr_id: String| TaskDetailQuery {
        tr_id,
        task_type: "DROP_OFF".into(),
    };
    cache
        .state
        .write()
        .unwrap()
        .parcels
        .extend((0..MAX_PARCELS).map(|n| (make(n.to_string()), Entry::default())));
    let query = make("extra".into());
    let task = StopTaskRef {
        parcel_id: "one".into(),
        query: Some(query.clone()),
        tracking: None,
        delivered: false,
    };
    let mut overflow = None;
    cache.record_stop_batch(
        &[query],
        &[TaskDetail {
            tr_id: "extra".into(),
            bag: Some("Green 6".into()),
            notes: vec!["Front door".into()],
            ..Default::default()
        }],
        &HashMap::new(),
        &mut overflow,
    );
    let result = cache.stop_with_overflow("stop", &[task], overflow.as_ref());
    assert_eq!(result.parcels[0].notes, ["Front door"]);
    assert_eq!(result.parcels[0].tote.as_deref(), Some("Green 6"));
    assert_eq!(cache.state.read().unwrap().parcels.len(), MAX_PARCELS);
}
