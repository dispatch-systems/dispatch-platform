use super::*;
use dispatch_core::collection::browser::http::FIXTURE;
use futures_util::FutureExt;
use tokio::net::TcpListener;

/// A stand-in Cortex's listener and origin, whose gates start anew: the system may hand out a port
/// an earlier test's stand-in had, whose gates outlive it, cooling still as it left them.
pub(crate) async fn listen() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{FIXTURE}:{}", listener.local_addr().unwrap().port());
    GATES.lock().unwrap().retain(|(at, _), _| *at != origin);
    (listener, origin)
}

/// A gate with every place it has held.
async fn full() -> (Arc<Gate>, Vec<Admitted>) {
    let gate = Arc::new(Gate::default());
    let mut held = Vec::new();
    for _ in 0..gate.width() {
        held.push(gate.admit().await);
    }
    (gate, held)
}

// A live read keeps more requests waiting than the gate admits, and asks for its next as soon as
// one is answered: a job's request that came before that one is admitted before it, however
// often the reader looks first.
#[tokio::test]
async fn a_free_place_goes_to_the_request_that_came_first() {
    let (gate, mut held) = full().await;
    let (first, second) = (gate.admit(), gate.admit());
    tokio::pin!(first, second);
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    held.pop();
    assert!(second.as_mut().now_or_never().is_none());
    assert!(gate.admit_now().is_none());
    let _admitted = first.await;
    assert!(second.as_mut().now_or_never().is_none());
    held.pop();
    second.await;
    assert!(gate.admit_now().is_some());
}

// A read cancelled while it waited leaves its place in line to those after it.
#[tokio::test]
async fn a_request_given_up_while_it_waits_holds_up_none_after_it() {
    let (gate, mut held) = full().await;
    let mut first = Box::pin(gate.admit());
    let second = gate.admit();
    tokio::pin!(second);
    assert!(first.as_mut().now_or_never().is_none());
    assert!(second.as_mut().now_or_never().is_none());
    drop(first);
    held.pop();
    second.await;
}

// A throttle another request meets while a read's authority is asked, the last thing it waits
// on, holds the read's request back: it is sent once the account has cooled, not into the
// cooldown.
#[tokio::test(start_paused = true)]
async fn a_throttle_met_while_the_authority_is_asked_holds_the_request_back() {
    let origin = "https://gate-authority.test";
    let gate = of(origin, "company-1");
    let (throttled, once) = (gate.clone(), AtomicBool::new(true));
    let authority: Box<Authority> = Box::new(move || {
        if once.swap(false, Ordering::SeqCst) {
            throttled.throttled(Duration::from_secs(10));
        }
        Box::pin(async { Ok(()) })
    });
    let turn = Turn::of(origin, "company-1", authority);
    let started = Instant::now();
    let sent = turn
        .ask("/fixture", || async { Ok(started.elapsed()) })
        .await;
    assert_eq!(sent.unwrap().ok(), Some(Duration::from_secs(10)));
}
