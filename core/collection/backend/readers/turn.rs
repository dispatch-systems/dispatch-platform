//! A live read's turn among the server's reads (`READS_AT_ONCE`), which it lets go of while it
//! only waits (`aside`), so a read a provider throttled holds up no other DSP's. What it does at
//! once (`together`) shares its turn, let go only while none of it works.
use futures_util::future::{Either, select};
use std::{future::Future, pin::pin, sync::Arc};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

tokio::task_local! {
    /// The turn of the live read under way.
    static TURN: Arc<Turn>;
}

/// A read's turn: held while any part of the read works.
pub(super) struct Turn {
    reads: Arc<Semaphore>,
    held: Mutex<Held>,
}
struct Held {
    /// The read's parts at work: one, but for what it does at once.
    parts: usize,
    turn: Option<OwnedSemaphorePermit>,
}
impl Turn {
    pub(super) fn new(reads: &Arc<Semaphore>, turn: OwnedSemaphorePermit) -> Arc<Self> {
        Arc::new(Self {
            reads: reads.clone(),
            held: Mutex::new(Held {
                parts: 1,
                turn: Some(turn),
            }),
        })
    }
    /// Runs `read` in this turn.
    pub(super) async fn run<T>(self: &Arc<Self>, read: impl Future<Output = T>) -> T {
        TURN.scope(self.clone(), read).await
    }
    /// One part more works, once the read holds a turn.
    async fn work(&self) {
        let mut held = self.held.lock().await;
        if held.turn.is_none() {
            held.turn = self.reads.clone().acquire_owned().await.ok();
        }
        held.parts += 1;
    }
    /// One part fewer works, and with none left the read's turn is another's.
    async fn rest(&self) {
        let mut held = self.held.lock().await;
        held.parts -= 1;
        if held.parts == 0 {
            held.turn = None;
        }
    }
}

/// `wait`, with the live read's turn let go meanwhile, unless something else it does at once
/// works, and held again after: for a read that has nothing to do until then, as a throttled
/// provider's. Outside a live read, `wait` alone.
pub async fn aside<T>(wait: impl Future<Output = T>) -> T {
    let Ok(turn) = TURN.try_with(Arc::clone) else {
        return wait.await;
    };
    turn.rest().await;
    let waited = wait.await;
    turn.work().await;
    waited
}

/// Both at once, as `futures_util::future::join`, each a part of the live read's turn, so one
/// that waits aside lets go of no turn the other works in.
pub async fn together<A, B>(
    one: impl Future<Output = A>,
    other: impl Future<Output = B>,
) -> (A, B) {
    let turn = TURN.try_with(Arc::clone).ok();
    if let Some(turn) = &turn {
        turn.work().await;
    }
    let rest = async || {
        if let Some(turn) = &turn {
            turn.rest().await;
        }
    };
    match select(pin!(one), pin!(other)).await {
        Either::Left((one, other)) => {
            rest().await;
            (one, other.await)
        }
        Either::Right((other, one)) => {
            rest().await;
            (one.await, other)
        }
    }
}

#[cfg(test)]
#[path = "../../tests/backend/readers/turn.rs"]
mod tests;
