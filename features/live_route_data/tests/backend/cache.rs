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
    let partial = cache.stop_details("stop", &tasks);
    assert_eq!(partial.parcels.len(), 1);
    assert_eq!(partial.parcels[0].id, "DROP_OFF");
    tokio::time::advance(std::time::Duration::from_secs(31)).await;
    let retry = cache.missing_queries(&tasks);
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
    let complete = cache.stop_details("stop", &tasks);
    assert_eq!(complete.parcels.len(), 2);
    assert!(complete.parcels[1].access_codes.is_empty());
    assert_eq!(complete.parcels[1].tote.as_deref(), Some("Red 1"));
}
