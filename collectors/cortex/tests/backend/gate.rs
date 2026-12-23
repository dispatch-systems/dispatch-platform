use super::*;
use futures_util::FutureExt;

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
