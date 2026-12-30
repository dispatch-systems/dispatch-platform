use super::*;
use dispatch_core::Error;
use std::cell::Cell;

#[tokio::test(start_paused = true)]
async fn a_minute_of_failures_is_shared_and_success_clears_the_retry_clock() {
    let gate = Gate::default();
    let load = Arc::default();
    let sent = Cell::new(0);
    let fail = || async {
        sent.set(sent.get() + 1);
        Err::<(), _>(Failure::Unavailable(Error::new(
            Code::ProviderUnavailable,
            502,
        )))
    };
    for delay in [0, 1, 2, 4, 8, 15, 15] {
        tokio::time::advance(Duration::from_secs(delay)).await;
        for _ in 0..10 {
            assert!(gate.run(&load, fail()).await.is_err());
        }
    }
    assert_eq!(sent.get(), 7);
    tokio::time::advance(Duration::from_secs(15)).await;
    gate.run(&load, async { Ok(()) }).await.unwrap();
    assert!(gate.run(&load, fail()).await.is_err());
    assert_eq!(sent.get(), 8);
}

#[tokio::test(start_paused = true)]
async fn an_outage_stops_a_scan_until_one_probe_recovers_only_that_service() {
    let protection = Protection::default();
    let gate = &protection.itineraries;
    let loads: Vec<Arc<Enrichment>> = (0..55).map(|_| Arc::default()).collect();
    let sent = Cell::new(0);
    for load in &loads {
        assert!(
            gate.run(load, async {
                sent.set(sent.get() + 1);
                Err::<(), _>(Failure::Unavailable(Error::new(
                    Code::ProviderUnavailable,
                    502,
                )))
            })
            .await
            .is_err()
        );
    }
    assert_eq!(sent.get(), 3);
    protection
        .tasks
        .run(&loads[0], async { Ok(()) })
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(15)).await;
    gate.run(&loads[3], async { Ok(()) }).await.unwrap();
    for load in &loads {
        gate.run(load, async { Ok(()) }).await.unwrap();
    }
}

fn queries(count: usize) -> Vec<TaskDetailQuery> {
    (0..count)
        .map(|index| TaskDetailQuery {
            tr_id: format!("{index:03}"),
            task_type: "DROP_OFF".into(),
        })
        .collect()
}

fn outage() -> Failure {
    Failure::Unavailable(Error::new(Code::ProviderUnavailable, 502))
}

#[tokio::test(start_paused = true)]
async fn a_background_outage_does_not_block_a_stop_or_override_its_own_retry_timer() {
    let gate = Gate::default();
    let loads = [Arc::default(), Arc::default(), Arc::default()];
    for load in &loads {
        let mut tasks = queries(50);
        let mut pass = gate.pass(load, Lane::Background, &mut tasks);
        let chunk = pass.next().unwrap();
        let _ = pass
            .read(chunk.len(), async { Err::<(), _>(outage()) })
            .await;
    }
    let mut stop = queries(1);
    let mut open = gate.pass(&loads[0], Lane::Stop, &mut stop);
    let request = open.next().unwrap();
    assert_eq!(
        open.read(request.len(), async { Ok(42) }).await.unwrap(),
        Some(42)
    );

    // Other viewers of the same stop still coalesce a real interactive failure.
    let attempts = Cell::new(0);
    for _ in 0..10 {
        let mut open = gate.pass(&loads[0], Lane::Stop, &mut stop);
        let request = open.next().unwrap();
        assert!(
            open.read(request.len(), async {
                attempts.set(attempts.get() + 1);
                Err::<(), _>(outage())
            })
            .await
            .unwrap()
            .is_none()
        );
    }
    assert_eq!(attempts.get(), 1);
    let counts: std::collections::HashMap<_, _> = gate.counts().into_iter().collect();
    assert_eq!(counts["task_bg_failed_26_50"], 3);
    assert_eq!(counts["task_stop_ok_1_12"], 1);
    assert_eq!(counts["task_stop_failed_1_12"], 1);
    assert_eq!(counts["task_stop_blocked"], 9);
    assert_eq!(counts["task_stop_items"], 2);
}

#[tokio::test(start_paused = true)]
async fn a_bad_batch_leaves_other_parcels_usable_and_only_the_failed_slice_to_retry() {
    use super::super::{ShiftCache, shape::StopTaskRef};
    use dispatch_cortex::routes::TaskDetail;
    use std::collections::HashMap;
    let cache = ShiftCache::default();
    let gate = &cache.protection.tasks;
    let load = Arc::default();
    let mut tasks = queries(119);
    tasks.push(TaskDetailQuery {
        tr_id: "000".into(),
        task_type: "PICK_UP".into(),
    });
    let tasks: Vec<_> = tasks
        .into_iter()
        .map(|query| StopTaskRef {
            parcel_id: format!("{}-{}", query.task_type, query.tr_id),
            query: Some(query),
            tracking: None,
            delivered: false,
        })
        .collect();
    let mut sent = vec![];
    for turn in 0..2 {
        let mut todo = cache.missing_queries(&tasks);
        let mut pass = gate.pass(&load, Lane::Background, &mut todo);
        while let Some(chunk) = pass.next() {
            assert!(chunk.iter().all(|q| q.task_type == chunk[0].task_type));
            let answer = pass
                .read(chunk.len(), async {
                    sent.push(chunk.len());
                    if sent.len() == 1 {
                        return Err(outage());
                    }
                    Ok(chunk
                        .iter()
                        .map(|q| TaskDetail {
                            tr_id: q.tr_id.clone(),
                            ..Default::default()
                        })
                        .collect::<Vec<_>>())
                })
                .await
                .unwrap();
            if let Some(details) = answer {
                assert!(cache.record_details(chunk, &details, &HashMap::new()));
            }
        }
        if turn == 0 {
            let partial = cache.stop_details("stop", &tasks);
            assert_eq!(partial.parcels.len(), 70);
            assert_eq!(cache.missing_queries(&tasks), queries(50));
            tokio::time::advance(Duration::from_secs(1)).await;
        }
    }
    assert_eq!(sent, [50, 25, 25, 19, 1, 25, 25]);
    assert!(cache.confirmed(&tasks));
    let counts: HashMap<_, _> = gate.counts().into_iter().collect();
    assert_eq!(counts["task_bg_items"], 170);
    assert_eq!(counts["task_bg_ok_13_25"], 5);
    assert_eq!(counts["task_loads_recovered"], 1);
}

#[tokio::test(start_paused = true)]
async fn repeated_failures_bound_work_rotate_past_bad_tasks_and_respect_throttling() {
    let gate = Gate::default();
    let load = Arc::default();
    let mut tasks = queries(300);
    let mut pass = gate.pass(&load, Lane::Background, &mut tasks);
    let mut sent = vec![];
    while let Some(chunk) = pass.next() {
        let _ = pass
            .read(chunk.len(), async {
                sent.push(chunk.len());
                Err::<(), _>(outage())
            })
            .await
            .unwrap();
    }
    assert_eq!(sent, [50, 25]);
    tokio::time::advance(Duration::from_secs(2)).await;
    let mut pass = gate.pass(&load, Lane::Background, &mut tasks);
    let next = pass.next().unwrap();
    assert_eq!(next[0].tr_id, "075");
    assert_eq!(next.len(), 12);
    let result = pass
        .read(next.len(), async {
            Err::<(), _>(Failure::Throttled(Error::new("throttled", 429)))
        })
        .await;
    assert!(matches!(result, Err(Failure::Throttled(_))));
}

#[tokio::test(start_paused = true)]
async fn a_stalled_lookup_leaves_time_for_the_final_access_check_and_stops_new_reads() {
    let gate = Gate::default();
    let load = Arc::default();
    let mut tasks = queries(120);
    let mut pass = gate.pass(&load, Lane::Stop, &mut tasks);
    let until = Instant::now() + super::super::DEADLINE;
    let mut answered = 0;
    let mut started = 0;
    while let Some(chunk) = pass.next() {
        let result = pass
            .read_stop(chunk.len(), until, |deadline| {
                started += 1;
                let attempt = started;
                async move {
                    if attempt == 1 {
                        return Ok(chunk.len());
                    }
                    assert!(deadline < until);
                    std::future::pending().await
                }
            })
            .await
            .unwrap();
        answered += result.unwrap_or_default();
    }
    assert_eq!(answered, 50);
    assert_eq!(started, 2);
    assert!(Instant::now() + Duration::from_millis(500) < until);

    // A request queued for the DSP turn may arrive with no network time left.
    let mut queued = gate.pass(&load, Lane::Stop, &mut tasks);
    let chunk = queued.next().unwrap();
    let result = queued
        .read_stop(chunk.len(), until, |_| async { Ok(()) })
        .await
        .unwrap();
    assert!(result.is_none());
    assert!(queued.next().is_none());
}

#[tokio::test(start_paused = true)]
async fn admission_expiry_keeps_earlier_answers_but_access_failures_still_stop_the_read() {
    let gate = Gate::default();
    let load = Arc::default();
    for code in [
        Code::ProviderUnavailable,
        Code::PermissionDenied,
        Code::CaptchaRequired,
        Code::RateLimited,
    ] {
        let mut tasks = queries(120);
        let mut pass = gate.pass(&load, Lane::Stop, &mut tasks);
        let until = Instant::now() + super::super::DEADLINE;
        let first = pass.next().unwrap();
        let ready = pass
            .read_stop(first.len(), until, |_| async { Ok(first.len()) })
            .await
            .unwrap();
        assert_eq!(ready, Some(50));
        let second = pass.next().unwrap();
        let result = pass
            .read_stop(second.len(), until, |deadline| async move {
                // Both the admission result and the timeout are ready on the same poll.
                tokio::time::sleep_until(deadline).await;
                if code == Code::RateLimited {
                    return Err::<(), _>(Failure::Throttled(Error::new(code, 429)));
                }
                Err(Failure::Stopped(Error::new(code, 503)))
            })
            .await;
        match code {
            Code::ProviderUnavailable => {
                assert!(matches!(result, Ok(None)));
                assert!(pass.next().is_none());
            }
            Code::RateLimited => assert!(matches!(result, Err(Failure::Throttled(_)))),
            _ => assert!(matches!(result, Err(Failure::Stopped(error)) if error.is(code))),
        }
    }
}
