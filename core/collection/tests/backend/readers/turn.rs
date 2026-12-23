//! A live read lets its turn go while it only waits, and holds it while any of what it does at
//! once works.
use super::*;
use futures_util::future::join;
use std::time::Duration;
use tokio::time::{Instant, sleep};

const MINUTE: Duration = Duration::from_secs(60);

/// How long into `read`, which has the only turn there is, another read has it, and keeps it
/// `for_`, then how long `read` took.
async fn beside(read: impl Future, for_: Duration) -> (Duration, Duration) {
    let reads = Arc::new(Semaphore::new(1));
    let turn = Turn::new(&reads, reads.clone().try_acquire_owned().unwrap());
    let began = Instant::now();
    let read = async move {
        turn.run(read).await;
        drop(turn);
        began.elapsed()
    };
    let other = async {
        let _turn = reads.acquire().await.unwrap();
        let had = began.elapsed();
        sleep(for_).await;
        had
    };
    let (took, had) = join(read, other).await;
    (had, took)
}
fn near(took: Duration, expected: Duration) -> bool {
    took.abs_diff(expected) < Duration::from_secs(1)
}

#[tokio::test(start_paused = true)]
async fn a_read_waiting_aside_goes_on_once_another_is_done_with_its_turn() {
    let (had, took) = beside(aside(sleep(MINUTE)), 2 * MINUTE).await;
    assert!(near(had, Duration::ZERO));
    assert!(near(took, 2 * MINUTE));
}

#[tokio::test(start_paused = true)]
async fn a_turn_is_held_until_all_a_read_does_at_once_only_waits() {
    // One of the two waits three minutes, whichever it is; the other works for one of them.
    let (waits, works) = (|| aside(sleep(3 * MINUTE)), || sleep(MINUTE));
    let (had, took) = beside(together(waits(), works()), Duration::ZERO).await;
    assert!(near(had, MINUTE));
    assert!(near(took, 3 * MINUTE));
    let (had, _) = beside(together(works(), waits()), Duration::ZERO).await;
    assert!(near(had, MINUTE));
    // Neither waiting, the turn is the read's to its end.
    let (had, _) = beside(together(works(), sleep(2 * MINUTE)), Duration::ZERO).await;
    assert!(near(had, 2 * MINUTE));
}
