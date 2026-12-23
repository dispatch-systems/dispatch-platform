//! A live read's turn among the server's reads (`READS_AT_ONCE`), which it lets go of while it
//! only waits (`aside`), so a read a provider throttled holds up no other DSP's.
use std::{future::Future, sync::Arc};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore};

tokio::task_local! {
    /// The turn of the live read under way.
    static TURN: Arc<Turn>;
}

/// A read's turn: held but while the read waits aside.
pub(super) struct Turn {
    reads: Arc<Semaphore>,
    held: Mutex<Option<OwnedSemaphorePermit>>,
}
impl Turn {
    pub(super) fn new(reads: &Arc<Semaphore>, held: OwnedSemaphorePermit) -> Arc<Self> {
        Arc::new(Self {
            reads: reads.clone(),
            held: Mutex::new(Some(held)),
        })
    }
    /// Runs `read` in this turn, held again as it ends.
    pub(super) async fn run<T>(self: &Arc<Self>, read: impl Future<Output = T>) -> T {
        let read = TURN.scope(self.clone(), read).await;
        self.take().await;
        read
    }
    /// Waits for a turn again, unless the read holds one.
    async fn take(&self) {
        let mut held = self.held.lock().await;
        if held.is_none() {
            *held = self.reads.clone().acquire_owned().await.ok();
        }
    }
    async fn leave(&self) {
        self.held.lock().await.take();
    }
}

/// `wait`, with the live read's turn let go meanwhile and taken again after: for a read that
/// has nothing to do until then, as a throttled provider's. Outside a live read, `wait` alone.
pub async fn aside<T>(wait: impl Future<Output = T>) -> T {
    let Ok(turn) = TURN.try_with(Arc::clone) else {
        return wait.await;
    };
    turn.leave().await;
    let waited = wait.await;
    turn.take().await;
    waited
}
