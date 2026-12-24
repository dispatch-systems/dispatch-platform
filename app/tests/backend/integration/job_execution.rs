//! A claimed job run to its outcome in fixture mode, where that is more than its collection
//! succeeding or failing: put back while no browser may start for it, or left to be recovered when
//! it can't be, stopped once its lease is lost, and kept as published when a heartbeat was waiting
//! meanwhile. A job whose saved session no longer opens isn't claimed while no browser may start.
use dispatch_core::{
    Changes, State,
    collection::{
        api::{
            jobs::{JobRow, JobStatus},
            metrics::JobOutcome,
        },
        jobs,
    },
    db::{self, Store},
    testing as common,
};
use dispatch_cortex as cortex;
use dispatch_paycom as paycom;
use dispatch_timecard::TimecardStore;
use serde_json::json;
use std::{sync::Arc, time::Duration};

const WORKER: &str = "worker";

/// A server whose DSP's Paycom signs in with `password`, and a collection of its timecards
/// that `WORKER` just claimed.
fn claimed(password: &str) -> (tempfile::TempDir, Store, Arc<State>, JobRow) {
    dispatch_backend::install();
    let (root, db, dsp) = common::bootstrapped();
    db.enable_all_features(&dsp).unwrap();
    let credentials = json!({"username":"probe","password":password});
    common::connect(&db, &dsp, paycom::PROVIDER, &credentials).unwrap();
    db.enqueue_timecards(&dsp, None, "collected").unwrap();
    let job = db.claim_job(WORKER, |_, _| true).unwrap().unwrap();
    let state = State::new(db.config.clone()).unwrap();
    (root, db, state, job)
}
/// Moves the paused clock on with the real one until `reached`, failing as `point` if it never
/// is: the clock stands still by itself while a database turn waits.
async fn until(point: &str, reached: impl Fn() -> bool) {
    const STEP: Duration = Duration::from_millis(1);
    let started = std::time::Instant::now();
    while !reached() {
        assert!(started.elapsed() < Duration::from_secs(60), "never {point}");
        std::thread::sleep(STEP);
        tokio::time::advance(STEP).await;
    }
}

#[tokio::test]
async fn a_job_no_browser_may_start_for_goes_back_with_its_attempt_unused() {
    let (_root, db, state, job) = claimed("fixture-password");
    // Another's browser holds the DSP's Paycom sign-in.
    let _signed_in = db.browser_lease(&job.dsp_id, paycom::PROVIDER).unwrap();
    let before = db::now();
    jobs::verify(state, job.clone(), WORKER.into()).await;
    let waiting = db.job_row(&job.id, None).unwrap();
    assert_eq!(waiting.status, JobStatus::Queued);
    assert_eq!(waiting.message, "Waiting for browser resources");
    assert_eq!((waiting.attempt, waiting.error), (0, None));
    assert!(waiting.started_at.is_none() && waiting.lease_owner.is_none());
    assert!(waiting.available_at >= before + 5000);
    assert!(db.metrics(&job.id).unwrap().is_empty());
    assert!(common::audit_actions(&db, &job.dsp_id, "collection.").is_empty());
}

#[tokio::test]
async fn a_job_that_cannot_be_put_back_is_recovered_once_its_lease_ends() {
    let (_root, db, state, job) = claimed("fixture-password");
    let _signed_in = db.browser_lease(&job.dsp_id, paycom::PROVIDER).unwrap();
    // Only putting a job back takes an attempt from it: that write fails, as on a full disk.
    db.jobs
        .exec(
            "CREATE TRIGGER full BEFORE UPDATE ON jobs WHEN NEW.attempt<OLD.attempt \
             BEGIN SELECT RAISE(ABORT,'full'); END",
            [],
        )
        .unwrap();
    jobs::verify(state, job.clone(), WORKER.into()).await;
    let left = db.job_row(&job.id, None).unwrap();
    assert_eq!((left.status, left.error), (JobStatus::Running, None));
    assert!(common::audit_actions(&db, &job.dsp_id, "collection.").is_empty());
    db.jobs
        .exec("UPDATE jobs SET lease_until=0 WHERE id=?", [&job.id])
        .unwrap();
    db.recover_jobs(false).unwrap();
    let recovered = db.job_row(&job.id, None).unwrap();
    assert_eq!(recovered.status, JobStatus::Queued);
}

#[tokio::test]
async fn a_job_whose_saved_session_no_longer_opens_waits_for_a_browser() {
    dispatch_backend::install();
    let (_root, db, dsp) = common::bootstrapped();
    db.enable_all_features(&dsp).unwrap();
    let credentials = json!({"username":"probe","password":"fixture-password"});
    common::connect(&db, &dsp, cortex::PROVIDER, &credentials).unwrap();
    let browsers = db.area(&dsp, "state").unwrap().join("browsers");
    let saved = db::private_dir(&browsers)
        .unwrap()
        .join("cortex-session.enc");
    db::write_private(&saved, b"saved with another key").unwrap();
    let kind = "cortex.weekly_scorecard.collect";
    let id = db
        .insert_job(&dsp, None, "waiting", kind, 1, &json!({}))
        .unwrap();
    // Signed in at a site rather than in fixture mode, a job needs a browser, and there is no
    // place for one.
    let mut config = db.config.clone();
    config.fixture_url = Some("http://fixture.dispatch.invalid:1".into());
    config.browser_capacity = 0;
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let scheduler = tokio::spawn(jobs::start(State::new(config).unwrap(), stopped));
    let row = || db.job_row(&id, None).unwrap();
    // The turn that looks for a job to run says what those left are waiting for.
    let queued = row().message;
    let looked = async {
        while row().message == queued {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), looked)
        .await
        .unwrap();
    let waiting = row();
    stop.send_replace(true);
    scheduler.await.unwrap().unwrap();
    assert_eq!(
        (waiting.status, waiting.started_at),
        (JobStatus::Queued, None)
    );
    assert!(saved.exists());
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_job_whose_lease_is_lost_stops_and_leaves_it_as_it_was_recovered() {
    // The work waits on the owner's verification, where only a heartbeat asks for the lease.
    let (_root, db, state, job) = claimed("require-verification");
    let running = tokio::spawn(jobs::verify(state.clone(), job.clone(), WORKER.into()));
    let row = || db.job_row(&job.id, None).unwrap();
    until("waiting on verification", || {
        row().status == JobStatus::WaitingVerification
    })
    .await;
    assert_eq!(state.browsers.active(), 1);
    let id = job.id.clone();
    let recovered = state.write(Changes::Nothing, move |db| {
        db.jobs
            .exec("UPDATE jobs SET lease_until=0 WHERE id=?", [id])?;
        db.recover_jobs(false)
    });
    recovered.await.unwrap();
    let stopped = tokio::time::timeout(Duration::from_secs(60), running);
    stopped.await.unwrap().unwrap();
    assert_eq!(state.browsers.active(), 0);
    assert_eq!(row().status, JobStatus::Queued);
    assert_eq!(row().error.as_deref(), Some("worker_interrupted"));
    let metrics = db.metrics(&job.id).unwrap();
    assert_eq!(metrics.len(), 1);
    assert_eq!(metrics[0].outcome, JobOutcome::Interrupted);
    assert!(common::audit_actions(&db, &job.dsp_id, "collection.").is_empty());
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_heartbeat_waiting_as_its_job_is_published_leaves_it_succeeded() {
    let (_root, db, state, job) = claimed("fixture-password");
    let row = || db.job_row(&job.id, None).unwrap();
    // The first heartbeat renews this lease, so the test sees that it came.
    let expiring = db::now() + 60_000;
    db.jobs
        .exec("UPDATE jobs SET lease_until=?", [expiring])
        .unwrap();
    let running = tokio::spawn(jobs::verify(state, job.clone(), WORKER.into()));
    until("collecting with its lease renewed", || {
        row().progress == 10 && row().lease_until != Some(expiring)
    })
    .await;
    // The jobs are locked, so the publication waits partway through its database turn.
    db.jobs.exec("BEGIN IMMEDIATE", []).unwrap();
    let paycom = db.collector(&job.dsp_id, paycom::PROVIDER).unwrap();
    let published = "SELECT count(*) FROM publications WHERE active=1";
    until("published", || paycom.count(published, []).unwrap() == 1).await;
    // The next heartbeat's turn comes only once the job is finished.
    tokio::time::advance(Duration::from_secs(5)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    db.jobs.exec("ROLLBACK", []).unwrap();
    running.await.unwrap();
    assert_eq!(row().status, JobStatus::Succeeded);
    assert_eq!(
        common::audit_actions(&db, &job.dsp_id, "collection."),
        ["collection.completed"]
    );
}
