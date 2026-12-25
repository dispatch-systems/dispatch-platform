mod executor;
mod maintenance;
mod queue;
mod reading;
mod scheduler;
pub use queue::{CancelJobs, JOBS_AT_ONCE, JobFacts};
pub use scheduler::start;
/// Runs a claimed job as the scheduler does, for the tests of every crate that watch one.
#[cfg(any(test, feature = "testing"))]
pub async fn run(
    state: std::sync::Arc<crate::State>,
    job: crate::collection::api::jobs::JobRow,
    owner: String,
) {
    executor::execute(state, job, owner).await;
}
