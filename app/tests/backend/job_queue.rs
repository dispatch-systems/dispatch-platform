//! The job queue takes every kind a registered collector collects, and only those, and hands
//! them to workers in turn: one a person asked for first, then the DSP that has waited longest,
//! as many at once as the server collects.
use dispatch_core::{
    collection::{
        api::jobs::{ActiveJobStatus, JobKind},
        jobs::JOBS_AT_ONCE,
        registry::Provider,
    },
    foundation::{config::Config, crypto},
    server::startup,
};
use serde_json::json;
use std::os::unix::fs::PermissionsExt;

#[test]
fn only_a_kind_a_registered_collector_collects_is_queued() {
    crate::install();
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut config = Config::load().unwrap();
    config.root = root.path().into();
    let store = startup::prepare_storage(config).unwrap();
    let dsp = crypto::id("dsp").unwrap();
    // The table takes any kind; only those a collector collects are queued.
    for kind in ["cortex.collect", "unknown.collect", ""] {
        let refused = store
            .insert_job(&dsp, None, kind, kind, 1, &json!({}))
            .unwrap_err();
        assert_eq!(
            (refused.code.as_str(), refused.status),
            ("operation_failed", 500)
        );
    }
    assert_eq!(
        store.jobs.count("SELECT count(*) FROM jobs", []).unwrap(),
        0
    );
    for kind in Provider::all().flat_map(Provider::job_kinds) {
        let job = store
            .insert_job(
                &dsp,
                Some("user".into()),
                kind,
                kind,
                3,
                &json!({"date":"2026-10-03"}),
            )
            .unwrap();
        let row = store.job_row(&job, Some(&dsp)).unwrap();
        assert_eq!(
            (
                row.kind.as_str(),
                row.idempotency_key.as_str(),
                row.connection_revision
            ),
            (kind, kind, 3)
        );
    }
}

#[cfg(all(feature = "timecard", feature = "vans"))]
#[test]
fn a_replayed_job_limits_the_batch_without_taking_another_slot() {
    crate::install();
    let (_root, store, dsp) = crate::testing::bootstrapped();
    let cortex = dispatch_cortex::PROVIDER;
    let paycom = dispatch_paycom::PROVIDER;
    for provider in [cortex, paycom] {
        crate::testing::ready_connection(&store, &dsp, provider).unwrap();
    }
    let vans = ("fleet".into(), cortex, json!({"collection":"vans"}));
    let queued = store
        .enqueue_batch(&dsp, None, std::slice::from_ref(&vans))
        .unwrap();
    // Paycom alone would fit. The fleet job limits this batch to five active jobs.
    let mut requests: Vec<_> = (1..=5)
        .map(|n| (format!("sync-{n}"), paycom, json!({})))
        .collect();
    requests.insert(1, vans);
    let error = store.enqueue_batch(&dsp, None, &requests).unwrap_err();
    assert_eq!((error.code.as_str(), error.status), ("queue_full", 429));
    assert_eq!(store.recent_jobs(Some(&dsp)).unwrap().len(), 1);

    // Both the replay and the new jobs show the DSP's current name.
    crate::testing::set_dsp(&store, &dsp, "Renamed Logistics", "UTC").unwrap();
    let jobs = store.enqueue_batch(&dsp, None, &requests[..5]).unwrap();
    assert_eq!(jobs.len(), 5);
    assert_eq!(jobs[1].id, queued[0].id);
    assert!(jobs.iter().all(|job| job.dsp_name == "Renamed Logistics"));
    assert_eq!(store.recent_jobs(Some(&dsp)).unwrap().len(), 5);
}

#[test]
fn queued_jobs_beyond_unknown_and_ineligible_pages_remain_claimable() {
    crate::install();
    let (_root, store) = dispatch_core::testing::store();
    let kind = Provider::all()
        .flat_map(Provider::job_kinds)
        .next()
        .unwrap();
    for (tenant, unknown) in [("unknown", true), ("waiting", false)] {
        for i in 0..250 {
            let id = store
                .insert_job(tenant, None, &format!("queued-{i}"), kind, 1, &json!({}))
                .unwrap();
            store.jobs.exec(
                "UPDATE jobs SET kind=CASE WHEN ? THEN 'future.collect' ELSE kind END,created_at='2026-01-01T00:00:00.000Z' WHERE id=?",
                rusqlite::params![unknown, id],
            ).unwrap();
        }
    }
    let first = store
        .insert_job("ready-a", None, "first", kind, 1, &json!({}))
        .unwrap();
    let same_dsp = store
        .insert_job("ready-a", None, "next", kind, 1, &json!({}))
        .unwrap();
    let second = store
        .insert_job("ready-b", None, "second", kind, 1, &json!({}))
        .unwrap();
    let third = store
        .insert_job("ready-c", None, "third", kind, 1, &json!({}))
        .unwrap();
    for (id, date) in [
        (&first, "2026-01-02"),
        (&same_dsp, "2026-01-03"),
        (&second, "2026-01-04"),
        (&third, "2026-01-05"),
    ] {
        store
            .jobs
            .exec("UPDATE jobs SET created_at=? WHERE id=?", [date, id])
            .unwrap();
    }
    let eligible = |tenant: &str, _: JobKind| tenant.starts_with("ready-");
    let claimed = store
        .claim_job("worker-a", eligible)
        .unwrap()
        .expect("runnable jobs beyond the first page");
    assert_eq!(claimed.id, first);
    assert!(claimed.held_by("worker-a"));
    let claimed = store.claim_job("worker-b", eligible).unwrap().unwrap();
    assert_eq!(claimed.id, second, "one worker at a time per DSP");
    let claimed = store.claim_job("worker-c", eligible).unwrap().unwrap();
    assert_eq!(claimed.id, third);
    assert!(store.claim_job("worker-d", eligible).unwrap().is_none());
    assert_eq!(
        store.job_row(&same_dsp, None).unwrap().status.as_str(),
        "queued"
    );
    assert_eq!(
        store
            .jobs
            .count(
                "SELECT count(*) FROM jobs WHERE kind='future.collect' AND status='queued'",
                []
            )
            .unwrap(),
        250
    );
}

#[test]
fn a_job_waiting_on_a_person_takes_none_of_the_places_jobs_collect_in() {
    crate::install();
    let (_root, store) = dispatch_core::testing::store();
    let kind = dispatch_cortex::PROVIDER.job_kind();
    for n in 0..JOBS_AT_ONCE + 2 {
        store
            .insert_job(&format!("dsp-{n}"), None, "nightly", kind, 1, &json!({}))
            .unwrap();
    }
    let claim = || store.claim_job("worker", |_, _| true).unwrap();
    let mut claimed: Vec<_> = (0..JOBS_AT_ONCE).map(|_| claim().unwrap()).collect();
    assert!(claim().is_none());
    let waiting = claimed.pop().unwrap().id;
    let status = ActiveJobStatus::WaitingVerification;
    store
        .progress(&waiting, "worker", 5, "Waiting", status)
        .unwrap();
    let resumes = || store.resume_job(&waiting, "worker").unwrap();
    let taking_its_place = claim().unwrap().id;
    assert!(claim().is_none());
    // Verified, it is one more only once another is done.
    assert!(!resumes());
    dispatch_core::testing::set_job_status(&store, &taking_its_place, "succeeded").unwrap();
    assert!(resumes());
    assert_eq!(
        store.job_row(&waiting, None).unwrap().status.as_str(),
        "running"
    );
    assert!(claim().is_none());
}

#[test]
fn a_job_a_person_asked_for_runs_before_those_queued_for_the_night() {
    crate::install();
    let (_root, store) = dispatch_core::testing::store();
    let kind = dispatch_cortex::PROVIDER.job_kind();
    store
        .insert_job("dsp-a", None, "nightly", kind, 1, &json!({}))
        .unwrap();
    let asked = store
        .insert_job("dsp-b", Some("user".into()), "asked", kind, 1, &json!({}))
        .unwrap();
    store
        .jobs
        .exec(
            "UPDATE jobs SET created_at='2026-01-01T00:00:00.000Z' WHERE dsp_id='dsp-a'",
            [],
        )
        .unwrap();
    let first = store.claim_job("worker", |_, _| true).unwrap().unwrap();
    assert_eq!(first.id, asked);
}

#[test]
fn a_dsp_runs_one_job_of_each_provider_at_a_time() {
    crate::install();
    let (_root, store) = dispatch_core::testing::store();
    let jobs: Vec<String> = [
        dispatch_paycom::PROVIDER,
        dispatch_cortex::PROVIDER,
        dispatch_cortex::PROVIDER,
    ]
    .into_iter()
    .enumerate()
    .map(|(i, provider)| {
        let id = store
            .insert_job(
                "dsp",
                None,
                &format!("job-{i}"),
                provider.job_kind(),
                1,
                &json!({}),
            )
            .unwrap();
        store
            .jobs
            .exec(
                "UPDATE jobs SET created_at=? WHERE id=?",
                [format!("2026-01-0{}", i + 1), id.clone()],
            )
            .unwrap();
        id
    })
    .collect();
    let claim = |owner: &str| {
        store
            .claim_job(owner, |_, _| true)
            .unwrap()
            .map(|job| job.id)
    };
    assert_eq!(claim("worker-a").as_ref(), Some(&jobs[0]));
    assert_eq!(
        claim("worker-b").as_ref(),
        Some(&jobs[1]),
        "Cortex runs while Paycom does"
    );
    assert_eq!(
        claim("worker-c"),
        None,
        "the next Cortex job waits for the first"
    );
    // The database holds it too: a second running job of one provider is refused.
    let refused = store
        .jobs
        .0
        .execute("UPDATE jobs SET status='running' WHERE id=?", [&jobs[2]])
        .unwrap_err();
    assert_eq!(
        refused.sqlite_error().map(|error| error.extended_code),
        Some(rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE),
        "{refused}"
    );
}
