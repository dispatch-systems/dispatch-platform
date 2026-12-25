//! Jobs and schedules running the features' collections from Paycom and Cortex: the queue's
//! limits, the lists each page reads, the facts an outcome records, and what the Timecard's
//! switch stops.
// A build that leaves features out drops the tests that need them, and what only they use.
#![cfg_attr(not(feature = "default"), allow(dead_code, unused_imports))]
use common::{seeded, store};
use dispatch_core::testing as common;
use dispatch_core::{
    accounts::Asker,
    collection::{jobs::JobFacts, schedules::Scheduled},
    db::{self, Store, s},
};
use dispatch_cortex as cortex;
#[cfg(feature = "dvic")]
use dispatch_dvic::DvicStore;
use dispatch_paycom as paycom;
#[cfg(feature = "timecard")]
use dispatch_timecard::TimecardStore;
use serde_json::json;

/// A DSP with a DVIC station and an enabled Cortex connection.
fn dvic_ready() -> (tempfile::TempDir, Store, String) {
    let (root, db, id) = common::bootstrapped();
    common::set_dsp(&db, &id, "Fixture Delivery", "America/Los_Angeles").unwrap();
    db.set_profile(
        &id,
        json!({"stationCode":"TST1","abbreviation":"FXTR","setupRequired":false}),
    )
    .unwrap();
    common::ready_connection(&db, &id, cortex::PROVIDER).unwrap();
    (root, db, id)
}

#[cfg(feature = "timecard")]
#[test]
fn accepted_employee_batches_replay_after_their_connections_are_disabled() {
    dispatch_backend::install();
    let (_root, db, id) = common::bootstrapped();
    db.enable_all_features(&id).unwrap();
    db.set_profile(&id, json!({"stationCode":"TST1","abbreviation":"TEST"}))
        .unwrap();
    let actor = common::platform_owner(&db);
    let timezone = db.find_dsp(&id).unwrap().timezone;
    db.publish_timecards(&id, &paycom::fixtures::fixture(&timezone).unwrap())
        .unwrap();
    let period = db
        .timecard_period(&id, None, None, None)
        .unwrap()
        .shift(-1)
        .unwrap();
    for provider in [paycom::PROVIDER, cortex::PROVIDER] {
        common::ready_connection(&db, &id, provider).unwrap();
    }
    let queued = db
        .enqueue_employee_sync(&id, actor.as_str().into(), "disabled-replay", &period)
        .unwrap();
    db.cancel_dsp(&id).unwrap();
    // This fixture changes core's connection state; the replay itself must still
    // pass through the feature's real collection entry point.
    for provider in [paycom::PROVIDER, cortex::PROVIDER] {
        db.collector(&id, provider)
            .unwrap()
            .exec("UPDATE connections SET enabled=0", [])
            .unwrap();
    }
    let replay = db
        .enqueue_employee_sync(&id, actor.as_str().into(), "disabled-replay", &period)
        .unwrap();
    assert!(!replay.paycom.enabled && !replay.cortex.enabled);
    assert_eq!(queued.paycom.jobs[0].id, replay.paycom.jobs[0].id);
    assert_eq!(
        queued
            .cortex
            .jobs
            .iter()
            .map(|job| &job.id)
            .collect::<Vec<_>>(),
        replay
            .cortex
            .jobs
            .iter()
            .map(|job| &job.id)
            .collect::<Vec<_>>()
    );
}

#[cfg(feature = "timecard")]
#[test]
fn a_collection_a_linked_platform_owner_asked_for_runs_with_their_access() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let id = db.dsp_at("nll").unwrap().unwrap().id;
    let people = db.dsp(&id).unwrap();
    // Their own role may collect nothing.
    people
        .exec("UPDATE roles SET permissions='[]' WHERE system=0", [])
        .unwrap();
    let member: (String,) = people
        .one_as(
            "SELECT id FROM users WHERE email='member@dispatch.test'",
            [],
        )
        .unwrap()
        .unwrap();
    let owner: (String,) = db
        .platform
        .one_as("SELECT id FROM users WHERE platform_owner=1", [])
        .unwrap()
        .unwrap();
    db.platform
        .exec(
            "INSERT INTO account_links(owner_id,dsp_id,member_id,linked_at) \
             SELECT id,?,?,'2026-01-01T00:00:00.000Z' FROM users WHERE platform_owner=1",
            [&id, &member.0],
        )
        .unwrap();
    // What the person asks for signed in to the DSP themselves has their own role's access.
    db.enqueue_timecards(&id, Some(member.0.as_str().into()), "themselves")
        .unwrap();
    let theirs = db.claim_job("worker", |_, _| true).unwrap().unwrap();
    let refused = |job: &str| db.guard(job, "worker").unwrap_err().code;
    assert_eq!(refused(&theirs.id), "permission_denied");
    db.finish(&theirs.id, "worker", Some("permission_denied"))
        .unwrap();
    let linked = Asker {
        id: &member.0,
        platform_owner: Some(&owner.0),
    };
    db.enqueue_timecards(&id, Some(linked), "linked").unwrap();
    let job = db.claim_job("worker", |_, _| true).unwrap().unwrap();
    db.guard(&job.id, "worker").unwrap();
    // A platform owner no longer active lends no access.
    db.platform
        .exec(
            "UPDATE users SET status='disabled' WHERE platform_owner=1",
            [],
        )
        .unwrap();
    assert_eq!(refused(&job.id), "permission_denied");
}

#[cfg(feature = "timecard")]
#[test]
fn queue_limits_and_authority_are_checked_again_before_publication() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let tenant = db
        .platform
        .one("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let id = s(&tenant, "id");
    let user = db
        .platform
        .one("SELECT id FROM users WHERE platform_owner=1", [])
        .unwrap()
        .unwrap();
    let actor = s(&user, "id");
    db.enqueue_timecards(id, Some(actor.into()), "request-0")
        .unwrap();
    assert_eq!(
        db.enqueue_timecards(id, Some(actor.into()), "another-manual")
            .unwrap_err()
            .code,
        "sync_in_progress"
    );
    // The underlying queue still bounds internal batches independently of the manual lock.
    let capacity = dispatch_core::manifest::registry()
        .keeper(paycom::timecards::JOB_KIND)
        .queue_capacity();
    for i in 1..capacity {
        db.enqueue_timecards(id, None, &format!("request-{i}"))
            .unwrap();
    }
    assert_eq!(
        db.enqueue_timecards(id, None, "overflow")
            .unwrap_err()
            .status,
        429
    );
    // A worker claims the oldest job, and jobs queued within one millisecond tie: the manual
    // request is made the oldest by its time, as it is by its order.
    db.jobs
        .exec(
            "UPDATE jobs SET created_at='2026-01-01T00:00:00.000Z' WHERE actor_id IS NOT NULL",
            [],
        )
        .unwrap();
    let job = db.claim_job("worker", |_, _| true).unwrap().unwrap();
    let jid = job.id.as_str();
    db.guard(jid, "worker").unwrap();
    assert!(db.claim_job("second", |_, _| true).unwrap().is_none());
    db.platform
        .exec("UPDATE users SET status='disabled' WHERE id=?", [actor])
        .unwrap();
    assert_eq!(
        db.guard(jid, "worker").unwrap_err().code,
        "permission_denied"
    );
    db.platform
        .exec("UPDATE users SET status='active' WHERE id=?", [actor])
        .unwrap();
    db.collector(id, dispatch_paycom::PROVIDER)
        .unwrap()
        .exec("UPDATE connections SET revision=revision+1", [])
        .unwrap();
    assert_eq!(
        db.guard(jid, "worker").unwrap_err().code,
        "connection_changed"
    );
    db.cancel(jid, id).unwrap();
    assert_eq!(db.guard(jid, "worker").unwrap_err().code, "job_cancelled");
}

#[test]
fn collection_outcomes_record_their_schedule_provider_collection_date_and_duration() {
    dispatch_backend::install();
    let (_root, db) = store();
    let started = db::at(db::now() - 108_000);
    let job = JobFacts {
        idempotency_key: "manual",
        provider: paycom::PROVIDER,
        kind: "paycom.collect",
        attempt: 1,
        max_attempts: 1,
        request: "{\"date\":\"2026-09-18\"}",
        started_at: Some(&started),
    };
    let (schedule, facts) = db.job_facts("missing", &job);
    assert!(schedule.is_none());
    assert_eq!(
        facts,
        [
            ("provider", None, Some("paycom".to_owned())),
            ("collection", None, Some("paycom.collect".to_owned())),
            ("date", None, Some("2026-09-18".to_owned())),
            ("duration", None, Some("108".to_owned())),
        ]
    );
    let job = JobFacts {
        idempotency_key: "schedule:gone:2026:flex:0",
        provider: cortex::PROVIDER,
        kind: "cortex.dvic.collect",
        request: "{}",
        started_at: None,
        ..job
    };
    let (schedule, facts) = db.job_facts("missing", &job);
    assert!(schedule.is_none());
    // Each of Cortex's collections is named for itself, not for the provider.
    assert_eq!(
        facts,
        [
            ("provider", None, Some("cortex".to_owned())),
            ("collection", None, Some("cortex.dvic.collect".to_owned())),
        ]
    );
    // A job that read several days names its first and last.
    let job = JobFacts {
        kind: "cortex.daily_performance.collect",
        request: "{\"dates\":[\"2026-10-01\",\"2026-10-02\",\"2026-10-03\"]}",
        ..job
    };
    let (_, facts) = db.job_facts("missing", &job);
    assert_eq!(
        facts[2..],
        [
            ("date", None, Some("2026-10-01".to_owned())),
            ("through", None, Some("2026-10-03".to_owned())),
        ]
    );
}

#[cfg(feature = "timecard")]
#[test]
fn schedule_deadlines_track_changes_and_due_ticks_are_idempotent() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let dsp = db
        .platform
        .one("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let id = s(&dsp, "id");
    assert!(
        !db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(d, _)| d == id)
    );
    let rule = json!({"collects":"paycom","kind":"times","days":[0,1,2,3,4,5,6],"times":["06:00"]});
    common::schedule(&db, id, "paycom", json!([rule])).unwrap();
    assert!(
        db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(d, at)| d == id && *at > db::now())
    );
    db.dsp(id)
        .unwrap()
        .exec(
            "UPDATE collection_schedules SET next_run='2026-01-01T00:00:00.000Z'",
            [],
        )
        .unwrap();
    assert!(db.schedule_due(id).unwrap().unwrap() > db::now());
    assert!(db.schedule_due(id).unwrap().unwrap() > db::now());
    assert_eq!(db.recent_jobs(Some(id)).unwrap().len(), 1);
    let paycom = Scheduled::named("paycom").unwrap();
    let revision = db.scheduled_collection(id, paycom, false).unwrap().revision;
    db.switch_rules(id, paycom, &json!({"revision":revision,"enabled":false}))
        .unwrap();
    assert_eq!(db.schedule_due(id).unwrap(), None);
    assert!(
        !db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(d, _)| d == id)
    );
}

/// A failed attempt is queued again only for a retryable code, a core one or a collector's,
/// and only while attempts remain; any other failure, and the last attempt's, ends the job.
#[cfg(feature = "timecard")]
#[test]
fn a_retryable_failure_is_queued_again_until_the_attempts_run_out() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let tenant = db
        .platform
        .one("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let id = s(&tenant, "id");
    let user = db
        .platform
        .one("SELECT id FROM users WHERE platform_owner=1", [])
        .unwrap()
        .unwrap();
    let actor = s(&user, "id");
    let fail = |key: &str, error: &str| {
        db.enqueue_timecards(id, Some(actor.into()), key).unwrap();
        let job = db.claim_job("worker", |_, _| true).unwrap().unwrap();
        db.finish(&job.id, "worker", Some(error)).unwrap();
        db.job_row(&job.id, Some(id)).unwrap()
    };
    for (key, error) in [
        ("core", "browser_lost"),
        ("cortex", "cortex_source_changed"),
    ] {
        let job = fail(key, error);
        assert_eq!(job.status.as_str(), "queued", "{error}");
        assert_eq!((job.attempt, job.max_attempts), (1, 3), "{error}");
        assert_eq!(job.error.as_deref(), Some(error));
        assert!(job.completed_at.is_none() && job.available_at > db::now());
        db.cancel_jobs(dispatch_core::collection::jobs::CancelJobs::Job {
            id: &job.id,
            dsp: id,
        })
        .unwrap();
    }
    assert_eq!(fail("other", "queue_full").status.as_str(), "failed");
    // The last attempt fails whatever its code.
    db.enqueue_timecards(id, Some(actor.into()), "last")
        .unwrap();
    db.jobs
        .exec(
            "UPDATE jobs SET attempt=max_attempts-1 WHERE idempotency_key='last'",
            [],
        )
        .unwrap();
    let job = db.claim_job("worker", |_, _| true).unwrap().unwrap();
    db.finish(&job.id, "worker", Some("browser_lost")).unwrap();
    let job = db.job_row(&job.id, Some(id)).unwrap();
    assert_eq!((job.status.as_str(), job.attempt), ("failed", 3));
}

#[cfg(feature = "timecard")]
#[test]
fn nothing_collects_for_a_dsp_without_the_timecard() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let tenant = db
        .platform
        .one("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let id = s(&tenant, "id");
    let user = db
        .platform
        .one("SELECT id FROM users WHERE platform_owner=1", [])
        .unwrap()
        .unwrap();
    let actor = s(&user, "id");
    db.enqueue_timecards(id, Some(actor.into()), "request-0")
        .unwrap();
    let job = db.claim_job("worker", |_, _| true).unwrap().unwrap();
    let jid = job.id.as_str();
    db.guard(jid, "worker").unwrap();
    let rule = json!({"collects":"paycom","kind":"times","days":[0,1,2,3,4,5,6],"times":["06:00"]});
    common::schedule(&db, id, "paycom", json!([rule])).unwrap();
    assert!(
        db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(dsp, _)| dsp == id)
    );

    let result = db
        .set_feature(
            id,
            dispatch_core::tenancy::catalog::automation("paycom").unwrap(),
            false,
            actor,
        )
        .unwrap();
    assert_eq!(
        result
            .changed
            .iter()
            .map(|(feature, _)| feature.id)
            .collect::<Vec<_>>(),
        ["timecard"]
    );
    assert_eq!(
        db.guard(jid, "worker").unwrap_err().code,
        "feature_disabled"
    );
    assert!(db.schedule_due(id).unwrap().is_none());
    assert!(
        !db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(dsp, _)| dsp == id)
    );
    // Its schedules are exactly as they were, and run again once the page is back.
    let enabled = db
        .dsp(id)
        .unwrap()
        .count(
            "SELECT count(*) FROM collection_schedules WHERE enabled=1",
            [],
        )
        .unwrap();
    db.set_feature(
        id,
        dispatch_core::tenancy::catalog::automation("paycom").unwrap(),
        true,
        actor,
    )
    .unwrap();
    assert_eq!(
        db.dsp(id)
            .unwrap()
            .count(
                "SELECT count(*) FROM collection_schedules WHERE enabled=1",
                []
            )
            .unwrap(),
        enabled
    );
    assert!(
        db.schedule_deadlines()
            .unwrap()
            .iter()
            .any(|(dsp, _)| dsp == id)
    );
    db.guard(jid, "worker").unwrap();
}

#[test]
fn listed_jobs_respect_the_cap_scope_names_and_attempt_order() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let dsps = db
        .platform
        .all("SELECT id,name FROM dsps ORDER BY id", [])
        .unwrap();
    let transaction = db.jobs.0.unchecked_transaction().unwrap();
    for index in 0..204 {
        let dsp = &dsps[index % dsps.len()];
        let job = format!("job-{index}");
        db.jobs.exec("INSERT INTO jobs(id,dsp_id,environment,kind,status,available_at,created_at,completed_at,release,connection_revision,idempotency_key) VALUES (?1,?2,'preview','paycom.collect','succeeded',0,?3,?3,'test',1,?1)",rusqlite::params![job,s(dsp,"id"),format!("2026-09-01T{index:04}")]).unwrap();
        for attempt in [2, 1] {
            db.jobs
                .exec(
                    "INSERT INTO job_metrics(job_id,attempt,owner,metrics) VALUES (?,?,'test',?)",
                    rusqlite::params![
                        job,
                        attempt,
                        serde_json::to_string(&dispatch_core::collection::metrics::Metrics::new(
                            &json!({"attempt":attempt})
                        ))
                        .unwrap()
                    ],
                )
                .unwrap();
        }
    }
    transaction.commit().unwrap();
    let recent = db.recent_jobs(None).unwrap();
    assert_eq!(recent.len(), 200);
    assert_eq!(recent[0].id, "job-203");
    assert_eq!(
        recent[0]
            .metrics
            .iter()
            .map(|m| m.attempt)
            .collect::<Vec<_>>(),
        vec![1, 2]
    );
    let dsp = &dsps[0];
    let scoped = db.recent_jobs(Some(s(dsp, "id"))).unwrap();
    assert_eq!(scoped.len(), 68);
    for row in scoped {
        assert_eq!(row.dsp_id, s(dsp, "id"));
        assert_eq!(row.dsp_name, s(dsp, "name"));
    }
}

#[test]
fn a_dsps_last_outcome_is_listed_however_many_of_other_dsps_came_since() {
    dispatch_backend::install();
    let (_root, db) = seeded();
    let dsps: Vec<(String,)> = db
        .platform
        .query_as("SELECT id FROM dsps ORDER BY id LIMIT 2", [])
        .unwrap();
    let [(quiet,), (busy,)] = &dsps[..] else {
        panic!("two DSPs are seeded")
    };
    let (now, kind) = (db::now(), "paycom.collect");
    // The failed one was tried again, so it ended after the newer one that succeeded.
    for (status, created, ended) in [("failed", 1, 5), ("succeeded", 2, 4), ("cancelled", 3, 6)] {
        let job = (status.to_owned(), db::at(now + created));
        common::finished_jobs(&db, quiet, kind, &[job]).unwrap();
        let sql = "UPDATE jobs SET status=?1,completed_at=?2 WHERE id=?1";
        db.jobs.exec(sql, [status, &db::at(now + ended)]).unwrap();
    }
    let newer: Vec<_> = (0..200)
        .map(|index| (format!("busy-{index}"), db::at(now + 1000 + index)))
        .collect();
    common::finished_jobs(&db, busy, kind, &newer).unwrap();
    let listed = db.recent_jobs(None).unwrap();
    // The busy DSP's own last outcome is among its 200, and isn't listed again.
    assert_eq!(listed.iter().filter(|j| j.dsp_id == *busy).count(), 200);
    let older: Vec<_> = listed[200..].iter().map(|j| j.id.as_str()).collect();
    assert_eq!(older, ["failed"]);
    // Nothing newer comes for a disabled DSP, so its last failure would never go.
    db.platform
        .exec("UPDATE dsps SET status='suspended' WHERE id=?", [quiet])
        .unwrap();
    assert_eq!(db.recent_jobs(None).unwrap().len(), 200);
}

#[cfg(feature = "dvic")]
#[test]
fn the_status_keeps_its_jobs_however_many_of_other_kinds_came_since() {
    dispatch_backend::install();
    let (_root, db, id) = dvic_ready();
    let job = db.enqueue_dvic(&id, None, "busy", None, 2, None).unwrap();
    let job = s(&job, "id").to_owned();
    // A busy DSP: more newer jobs of another kind than the latest 200 hold.
    let others: Vec<_> = (0..201)
        .map(|index| (format!("paycom-{index}"), db::at(db::now() + 1000 + index)))
        .collect();
    common::finished_jobs(&db, &id, "paycom.collect", &others).unwrap();
    let listed = |jobs: Vec<dispatch_core::collection::api::jobs::PublicJob>| {
        jobs.into_iter().map(|j| j.id).collect::<Vec<_>>()
    };
    assert!(!listed(db.recent_jobs(Some(&id)).unwrap()).contains(&job));
    assert_eq!(listed(db.dvic_status(&id).unwrap().jobs), [job]);
    // The other way round: the Timecard's list keeps its own jobs however many DVIC jobs
    // came since.
    let others: Vec<_> = (0..201)
        .map(|index| (format!("dvic-{index}"), db::at(db::now() + 5000 + index)))
        .collect();
    common::finished_jobs(&db, &id, "cortex.dvic.collect", &others).unwrap();
    let others = listed(db.recent_jobs_in(&id, &["paycom.collect"]).unwrap());
    assert_eq!(others.len(), 200);
    assert!(others.iter().all(|j| j.starts_with("paycom-")));
}
