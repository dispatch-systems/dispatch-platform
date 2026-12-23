//! A live read lets its turn go while it only waits, and holds it while any of what it does at
//! once works. One whose browser waited for its place has its whole time to read after.
use super::*;
use futures_util::FutureExt;
use tokio::{sync::oneshot, time::sleep};

const MINUTE: Duration = Duration::from_secs(60);

/// The only turn there is, a read's that waits for five minutes at most, and reads for as long.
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
}

#[tokio::test(start_paused = true)]
async fn a_read_has_its_whole_time_once_its_browsers_place_comes() {
    let (_reads, turn) = only_turn();
    let read = async {
        let place = admitted(sleep(4 * MINUTE)).await;
        sleep(4 * MINUTE).await;
        place
    };
    assert!(turn.run(read).await.unwrap().is_some());
    // One that comes once the read is late is none.
    let (_reads, turn) = only_turn();
    let place = turn.run(admitted(sleep(6 * MINUTE))).await;
    assert!(place.unwrap().is_none());
}
