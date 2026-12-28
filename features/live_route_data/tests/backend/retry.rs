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
