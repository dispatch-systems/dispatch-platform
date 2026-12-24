use crate::collection::registry::Provider;
use crate::{
    Changes, Code, Error, Result, State,
    collection::{
        api::{
            jobs::{ActiveJobStatus, JobRow, JobStatus},
            types::CollectionChange,
        },
        browser::ProviderAuthority,
        metrics::{self as job_metrics, Metrics, Phase, Recorder},
    },
    db::Store,
    manifest::{
        Keeper,
        events::{self, CollectionSucceeded},
        registry,
    },
    server::cache::DataDomain,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
/// Runs a claimed job to its outcome, waiting its turn at the database rather than being
/// turned away (`State::patiently`).
pub(super) async fn execute(state: Arc<State>, job: JobRow, owner: String) {
    State::patiently(run(state, job, owner)).await
}

async fn run(state: Arc<State>, job: JobRow, owner: String) {
    let execution = Arc::new(Execution::new(state, job, owner));
    let result = execution.supervise().await;
    // A settings-page browser or another just-claimed job may win admission.
    let turned_away = result
        .as_ref()
        .is_err_and(|error| error.is_any(Code::ADMISSION_BUSY));
    if turned_away {
        match execution.defer().await {
            Ok(true) => return,
            Ok(false) => {}
            // Finding no browser free is no failure of the job's: its lease ends, and it is
            // recovered as any left unfinished, to the queue while it has attempts left.
            Err(error) => return super::scheduler::failed("job_defer_failed", &error),
        }
    }
    execution.settle(result).await;
}

/// A job's work, running as a task of its own, stopped with the execution waiting on it, as
/// when the scheduler stops.
struct Work(tokio::task::JoinHandle<Result<()>>);
impl Drop for Work {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// One attempt at a claimed job, by the worker that claimed it.
struct Execution {
    state: Arc<State>,
    job: JobRow,
    owner: String,
    metrics: Recorder,
    provider: Provider,
    /// The collector collects; the feature that keeps the collection binds, stages and
    /// publishes it.
    keeper: &'static dyn Keeper,
}
impl Execution {
    fn new(state: Arc<State>, job: JobRow, owner: String) -> Self {
        Self {
            metrics: Recorder::start(&job),
            provider: job.provider(),
            keeper: registry().keeper(job.kind.as_str()),
            state,
            job,
            owner,
        }
    }
    /// What its outcome changes.
    fn changes(&self) -> Changes {
        Changes::Domain(
            self.job.dsp_id.clone(),
            DataDomain::collection(self.job.kind),
        )
    }

    /// Signs in, collects and publishes.
    async fn work(self: Arc<Self>) -> Result<()> {
        let (state, job, owner) = (&self.state, &self.job, &self.owner);
        let (metrics, collector) = (&self.metrics, self.provider.collector());
        let run = self.clone();
        state
            .read(move |db| db.guard(&run.job.id, &run.owner).map(|_| ()))
            .await?;
        metrics.phase(Phase::Authentication);
        let session = state
            .ensure_provider_browser(
                &job.dsp_id,
                false,
                self.provider,
                ProviderAuthority::Job {
                    id: job.id.clone(),
                    owner: owner.clone(),
                },
            )
            .await?;
        if let Some(saved) = session.saved_session() {
            metrics.saved_session(saved);
        }
        session.verified(state, &job.id, owner, metrics).await?;
        let request: Value = serde_json::from_str(&job.request)?;
        let run = self.clone();
        let request = state
            .read(move |db| run.keeper.bind(db, &run.job.dsp_id, &request))
            .await?;
        let message = collector.progress(&request);
        let run = self.clone();
        state
            .write(Changes::Nothing, move |db| {
                let (id, owner) = (&run.job.id, &run.owner);
                db.guard(id, owner)?;
                db.progress(id, owner, 10, message, ActiveJobStatus::Running)
            })
            .await?;
        metrics.phase(Phase::Collection);
        let collected = session
            .collect(state, &job.id, owner, metrics, &request, job.attempt)
            .await?;
        metrics.counts(collector.counts(&collected.data));
        // Work that needs no database first; then staging stores what it can in short
        // steps, so the platform lock is only ever taken for moments.
        let collected = collector.prepare(collected)?;
        metrics.phase(Phase::Publication);
        let collected = self
            .keeper
            .stage(state, &job.dsp_id, &job.id, owner, collected)
            .await?;
        let run = self.clone();
        state
            .write(self.changes(), move |db| {
                let (id, owner) = (&run.job.id, &run.owner);
                db.guard(id, owner)?;
                run.keeper.publish(db, &run.job.dsp_id, id, collected)?;
                run.metrics.finish("succeeded", None);
                db.jobs.transaction(|| {
                    db.save_metrics(id, owner, &run.metrics.snapshot())?;
                    db.finish(id, owner, None)
                })
            })
            .await
    }

    /// Runs the work to its result, keeping its lease and sampling its browser's memory
    /// meanwhile.
    async fn supervise(self: &Arc<Self>) -> Result<()> {
        // The work runs as a task of its own, so a heartbeat never leaves it parked partway
        // through a database call, holding a slot it was given while the heartbeat waits for one.
        let mut task = Work(tokio::spawn(State::patiently(self.clone().work())));
        let mut heartbeat = tokio::time::interval(Duration::from_secs(5));
        let mut sample = tokio::time::interval(Duration::from_secs(1));
        sample.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                joined = &mut task.0 => {
                    return joined.unwrap_or_else(|_| Err(Error::new("operation_failed", 500)));
                }
                _ = sample.tick() => self.sample_memory().await,
                _ = heartbeat.tick() => {
                    // A publication may have finished the job while this waited for the lock:
                    // the task's own outcome then stands, not the lease it released, so it is
                    // left to return it. Any other lost lease stops the work.
                    if let Err(error) = self.renew_lease().await {
                        if !self.has_status(JobStatus::Succeeded).await {
                            task.0.abort();
                        }
                        return (&mut task.0).await.unwrap_or(Err(error));
                    }
                }
            }
        }
    }
    async fn sample_memory(&self) {
        let session = self
            .state
            .browsers
            .get_for(&self.job.dsp_id, self.provider)
            .filter(|session| session.revision == self.job.connection_revision);
        let Some(session) = session else { return };
        let Some(pid) = session.process_id() else {
            return;
        };
        let sampled = tokio::task::spawn_blocking(move || {
            job_metrics::memory(pid)
                .ok_or_else(|| !std::path::Path::new(&format!("/proc/{pid}")).exists())
        });
        match sampled.await {
            Ok(Ok(memory)) => {
                session.observe_memory(&memory);
                self.metrics.observe(memory);
            }
            // The driver closed its browser and reads without one.
            Ok(Err(true)) => session.browser_exited(),
            _ => {}
        }
    }
    /// Keeps the job this worker's. The samples since the last heartbeat are saved with the
    /// lease, in its one turn: nothing reads a running job's metrics more often.
    async fn renew_lease(self: &Arc<Self>) -> Result<()> {
        let (run, snapshot) = (self.clone(), self.metrics.snapshot());
        self.state
            .write(Changes::Nothing, move |db| {
                db.renew_lease(&run.job.id, &run.owner)?;
                let _ = db.save_metrics(&run.job.id, &run.owner, &snapshot);
                Ok(())
            })
            .await
    }
    /// Whether the job is stored with `status`: not, when it can't be read.
    async fn has_status(&self, status: JobStatus) -> bool {
        let id = self.job.id.clone();
        self.state
            .read(move |db| Ok(db.job_row(&id, None)?.status == status))
            .await
            .unwrap_or(false)
    }

    /// Puts the job back to wait for a browser, if it is still this worker's: whether it was.
    async fn defer(self: &Arc<Self>) -> Result<bool> {
        let run = self.clone();
        self.state
            .write(Changes::Nothing, move |db| {
                db.defer_job(&run.job.id, &run.owner, run.job.attempt)
            })
            .await
    }

    /// Closes the attempt's browser, then records and announces how it ended.
    async fn settle(self: &Arc<Self>, result: Result<()>) {
        let (state, job, metrics) = (&self.state, &self.job, &self.metrics);
        if let Err(error) = &result {
            let cancelled = self.has_status(JobStatus::Cancelled).await;
            metrics.finish(
                if cancelled || error.is_any(Code::WITHDRAWN) {
                    "cancelled"
                } else {
                    "failed"
                },
                Some(if cancelled {
                    "job_cancelled"
                } else {
                    &error.code
                }),
            );
        }
        state
            .browsers
            .revoke_provider_revision(&job.dsp_id, job.connection_revision, self.provider)
            .await;
        let error = result.err().map(|error| error.code);
        let succeeded = error.is_none();
        let snapshot = metrics.snapshot();
        // Request logs cannot explain a failed sync; record each attempt's outcome.
        crate::foundation::observability::event(
            if succeeded { "info" } else { "warn" },
            "job.finished",
            json!({"jobId":job.id,"dspId":job.dsp_id,"kind":job.kind.as_str(),
                "attempt":job.attempt,"error":error,"metrics":job_metrics::summary(&snapshot)}),
        );
        let run = self.clone();
        let _ = state
            .write(self.changes(), move |db| {
                run.record(db, error.as_deref(), &snapshot)
            })
            .await;
        let keeps = self.keeper.keeps();
        if succeeded {
            events::publish(state, &job.dsp_id, CollectionSucceeded { keeps }).await;
        }
        state
            .updates
            .changed(&job.dsp_id, keeps, CollectionChange::finished(job));
        crate::collection::release_memory().await;
    }
    /// Finishes a failed job, and writes the attempt's outcome to the DSP's log.
    fn record(&self, db: &Store, error: Option<&str>, metrics: &Metrics) -> Result<()> {
        let job = &self.job;
        if let Some(error) = error {
            db.jobs.transaction(|| {
                db.save_metrics(&job.id, &self.owner, metrics)?;
                db.finish(&job.id, &self.owner, Some(error))
            })?;
        }
        // Cancelling is recorded by whoever cancelled; it is not a failure.
        if error.is_some_and(|error| Code::text_is_any(error, &[Code::JobCancelled])) {
            return Ok(());
        }
        let (schedule, facts) = db.job_facts(&job.dsp_id, &job.into());
        // An attempt that will run again is not yet the collection's outcome.
        let retrying = db.job_row(&job.id, None)?.status == JobStatus::Queued;
        db.audit_ref(
            job.actor_id.as_deref(),
            Some(&job.dsp_id),
            if retrying {
                "collection.retrying"
            } else if error.is_some() {
                "collection.failed"
            } else {
                "collection.completed"
            },
            error.unwrap_or(""),
            schedule.as_deref(),
            &facts,
            Some(("job", &job.id)),
        )
    }
}
