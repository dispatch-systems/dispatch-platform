//! A live read lets its turn go while it only waits, and holds it while any of what it does at
//! once works. What it waits for its browser's place is no part of its time to read, and one
//! late for that place or its turn again keeps neither.
use super::*;
use futures_util::FutureExt;
use tokio::{
    sync::oneshot,
    time::{advance, sleep},
};

const MINUTE: Duration = Duration::from_secs(60);

/// The only turn there is, a read's that is late in five minutes, and reads for as long.
fn only_turn() -> (Arc<Semaphore>, Arc<Turn>) {
    let reads = Arc::new(Semaphore::new(1));
    let turn = reads.clone().try_acquire_owned().unwrap();
    let time = 5 * MINUTE;
    let turn = Turn::new(&reads, turn, Instant::now() + time, time);
    (reads, turn)
}

#[tokio::test]
async fn a_read_waiting_aside_goes_on_once_another_is_done_with_its_turn() {
    let (reads, turn) = only_turn();
    let (done, waits) = oneshot::channel::<()>();
    let mut read = pin!(turn.run(aside(waits)));
    assert!(read.as_mut().now_or_never().is_none());
    let other = reads.try_acquire().unwrap();
    done.send(()).unwrap();
    assert!(read.as_mut().now_or_never().is_none());
    drop(other);
    assert!(read.now_or_never().is_some());
}

#[tokio::test]
async fn a_turn_is_held_until_all_a_read_does_at_once_only_waits() {
    for waits_first in [true, false] {
        let (reads, turn) = only_turn();
        let (waited, waits) = oneshot::channel::<()>();
        let (worked, works) = oneshot::channel::<()>();
        let (waits, works) = (aside(waits).boxed(), works.boxed());
        let (one, other) = if waits_first {
            (waits, works)
        } else {
            (works, waits)
        };
        let mut read = pin!(turn.run(together(one, other)));
        assert!(read.as_mut().now_or_never().is_none());
        assert!(reads.try_acquire().is_err());
        worked.send(()).unwrap();
        assert!(read.as_mut().now_or_never().is_none());
        let other = reads.try_acquire().unwrap();
        waited.send(()).unwrap();
        assert!(read.as_mut().now_or_never().is_none());
        drop(other);
        assert!(read.now_or_never().is_some());
    }
    // Neither waiting, the turn is the read's until both are done.
    let (reads, turn) = only_turn();
    let (one_worked, one) = oneshot::channel::<()>();
    let (other_worked, other) = oneshot::channel::<()>();
    let mut read = pin!(turn.run(together(one, other)));
    one_worked.send(()).unwrap();
    assert!(read.as_mut().now_or_never().is_none());
    assert!(reads.try_acquire().is_err());
    other_worked.send(()).unwrap();
    assert!(read.now_or_never().is_some());
}

#[tokio::test(start_paused = true)]
async fn what_a_read_waits_for_its_browsers_place_is_no_part_of_its_time() {
    // It works before the place comes, two minutes on, and after: for five minutes at most.
    for (before, after, whole) in [(0, 4, true), (1, 3, true), (2, 4, false)] {
        let (_reads, turn) = only_turn();
        let read = turn.run(async {
            sleep(before * MINUTE).await;
            assert!(admitted(sleep(2 * MINUTE)).await.is_some());
            sleep(after * MINUTE).await;
        });
        assert_eq!(read.await.is_ok(), whole, "{before} and {after} minutes");
    }
}

#[tokio::test(start_paused = true)]
async fn a_read_late_for_its_turn_lets_its_browsers_place_go() {
    let (reads, turn) = only_turn();
    let places = Semaphore::new(0);
    let mut read = pin!(turn.run(admitted(places.acquire())));
    assert!(read.as_mut().now_or_never().is_none());
    let other = reads.try_acquire().unwrap();
    places.add_permits(1);
    assert!(read.as_mut().now_or_never().is_none());
    assert!(places.try_acquire().is_err());
    advance(6 * MINUTE).await;
    assert!(read.as_mut().now_or_never().is_none());
    assert!(places.try_acquire().is_ok());
    drop(other);
    assert!(read.await.unwrap().is_none());
}
