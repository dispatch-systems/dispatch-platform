//! What a session asks of a provider's driver: its browser's, or one that needs none
//! (`Collector::direct`), or one reading with the session a sign-in saved until it needs a
//! browser (`Collector::resumed`). Nothing outside this directory knows which one it is
//! driving.
use super::{browseros, http::SignedIn};
use crate::{
    Changes, Result, State,
    collection::{
        api::{jobs::ActiveJobStatus, types::ConnectionCheck},
        metrics::Recorder,
    },
};
use serde_json::Value;
use std::{future::Future, pin::Pin, sync::Arc};

pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

/// The claimed job a driver is collecting for.
pub struct Run<'a> {
    pub state: &'a Arc<State>,
    pub job: &'a str,
    pub owner: &'a str,
    pub timezone: &'a str,
    pub metrics: &'a Recorder,
    pub request: &'a Value,
    /// 1 for a job's first attempt.
    pub attempt: i64,
}
impl Run<'_> {
    /// Shown on the job. Fails once the job is cancelled or no longer this worker's.
    pub async fn progress(&self, progress: i64, message: String) -> Result<()> {
        let job = self.job.to_owned();
        let owner = self.owner.to_owned();
        self.state
            .write(Changes::Nothing, move |db| {
                db.guard(&job, &owner)?;
                db.progress(&job, &owner, progress, &message, ActiveJobStatus::Running)
            })
            .await
    }
}

/// A finished, unpublished collection, handed to its keeper's `publish`.
pub struct Collected {
    pub data: Value,
    /// Set by a collector that resolves what it collected while collecting, in a form
    /// only it and the collection's keeper read.
    pub scope: Option<Value>,
}

pub trait Driver: Send {
    /// One connection command: `start`, `check`, `verify`, `complete_assistance`,
    /// `screenshot` or `assist`. Answers an event whose `type` names the outcome.
    fn request(&mut self, command: Value) -> Pending<'_, Value>;
    fn collect<'a>(&'a mut self, run: &'a Run<'a>) -> Pending<'a, Collected>;
    /// The browser to close with the session. A driver without one has nothing to close.
    fn browser(&self) -> Option<&browseros::Session>;
    /// The provider's session as it holds it now, for the next job to start from with no
    /// browser (`saved`): none for a driver whose sessions nothing reads over HTTP, or whose
    /// browser has closed.
    fn session(&self) -> Pending<'_, Option<SignedIn>> {
        Box::pin(async { Ok(None) })
    }
    /// What a driver without a browser asks of its provider as it connects, and how each
    /// went the last time it did: each waiting before then. One with a browser has none.
    fn checks(&self) -> Vec<ConnectionCheck> {
        Vec::new()
    }
}
