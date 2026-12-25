//! What's broken, as a look finds it at a DSP that collects from Paycom and Cortex, reads its
//! routes live and has a phone: each thing listed while it's wrong and gone once it isn't, and
//! emailed to the platform's owners once as the next look still finds it, what couldn't be looked
//! at staying as it was. The server's own storage and backup are told of too. It looks by itself.
use dispatch_core::{
    Code, Error, State,
    backups::{PLATFORM, api::types::KeepUnit, history, schedule::Keep},
    collection::{jobs, registry::Provider, schedules::Scheduled},
    db::{self, Store, at},
    foundation::{
        clock,
        config::{BackupStore, ObjectStore},
        crypto,
    },
    platform_owner::troubles::look,
    testing,
};
use dispatch_cortex as cortex;
use dispatch_paycom as paycom;
use rusqlite::params;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};

const DVIC: &str = "cortex.dvic.collect";
const WORKER: &str = "worker";
const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

struct Platform {
    _root: tempfile::TempDir,
    db: Store,
    state: Arc<State>,
    dsp: String,
    /// Noon where the DSP is.
    noon: i64,
    /// The storage left, in bytes, where it can be read.
    free: Option<u64>,
}
/// A DSP whose services are connected and have worked, with every feature on.
fn platform() -> Platform {
    crate::install();
    let (root, db, dsp) = testing::bootstrapped();
    testing::set_dsp(&db, &dsp, "Northline Logistics", "America/Chicago").unwrap();
    db.enable_all_features(&dsp).unwrap();
    feature(&db, &dsp, "live_route_data", true);
    db.set_profile(&dsp, json!({"stationCode":"DEMO1"}))
        .unwrap();
    for provider in [paycom::PROVIDER, cortex::PROVIDER] {
        stands(&db, &dsp, provider, "ready", None);
    }
    let noon = clock::date("2026-10-20").unwrap().at(12, 0, 0, 0);
    let noon = clock::instant(&clock::zone("America/Chicago").unwrap(), noon).unwrap();
    let state = State::new(db.config.clone()).unwrap();
    Platform {
        _root: root,
        db,
        state,
        dsp,
        noon,
        free: Some(15 << 30),
    }
}
impl Platform {
    /// What a look at `now` leaves listed.
    async fn listed(&self, now: i64) -> Vec<String> {
        let free = self.free.ok_or_else(|| Error::new("operation_failed", 500));
        look(&self.state, now, free).await.unwrap();
        self.open()
    }
    /// What the last look left listed, the server's own first.
    fn open(&self) -> Vec<String> {
        let open: Vec<(String,)> = self
            .db
            .platform
            .query_as(
                "SELECT words FROM troubles WHERE ended_at IS NULL \
                 ORDER BY dsp_id IS NOT NULL,id",
                [],
            )
            .unwrap();
        open.into_iter().map(|(words,)| words).collect()
    }
    /// The notices queued to the owner, oldest first.
    fn emails(&self) -> Vec<Value> {
        let queued: Vec<(String, String)> = self
            .db
            .platform
            .query_as(
                "SELECT id,encrypted_message FROM outbox WHERE kind='trouble' ORDER BY rowid",
                [],
            )
            .unwrap();
        queued
            .iter()
            .map(|(id, message)| crypto::decrypt(&self.db.key, id, message).unwrap())
            .collect()
    }
}
/// Leaves the DSP's connection to `provider`, verified before, as `status` with `error`.
fn stands(db: &Store, dsp: &str, provider: Provider, status: &str, error: Option<&str>) {
    db.collector(dsp, provider)
        .unwrap()
        .exec(
            "UPDATE connections SET enabled=1,updated_at=?1,verified_at=?1,status=?2,error=?3 \
             WHERE provider=?4",
            params![at(0), status, error, provider.id()],
        )
        .unwrap();
}
/// Leaves the DSP's connection to `provider` not verified since its credentials were saved.
fn unverified(db: &Store, dsp: &str, provider: Provider) {
    db.collector(dsp, provider)
        .unwrap()
        .exec("UPDATE connections SET verified_at=NULL", [])
        .unwrap();
}
/// Switches one of the DSP's features on or off, as the platform owner does.
fn feature(db: &Store, dsp: &str, name: &str, enabled: bool) {
    let owner = testing::platform_owner(db);
    db.set_feature(dsp, name, enabled, &owner).unwrap();
}
/// Queues a DVIC collection and runs it once, to `error` or as it succeeds.
fn collected(db: &Store, dsp: &str, key: &str, error: Option<&str>) {
    db.insert_job(dsp, None, key, DVIC, 1, &json!({})).unwrap();
    run(db, error);
}
/// Runs the queued DVIC collection once more.
fn run(db: &Store, error: Option<&str>) {
    let job = db.claim_job(WORKER, |_, _| true).unwrap().unwrap();
    db.finish(&job.id, WORKER, error).unwrap();
}
/// Records a live read of the DSP's routes that began at `began`, kept or failed.
fn read_live(db: &Store, dsp: &str, began: i64, kept: bool) {
    let (outcome, code) = match kept {
        true => ("kept", None),
        false => ("failed", Some("provider_none")),
    };
    db.jobs
        .exec(
            "INSERT INTO live_reads(reader,dsp_id,day,at,ms,outcome,code) \
             VALUES ('live_route_data.routes',?,'2026-10-20',?,1000,?,?)",
            params![dsp, began, outcome, code],
        )
        .unwrap();
}
/// Queues the run of Timecards' schedule `rule` that was due at `due`.
fn queued(db: &Store, dsp: &str, rule: &str, due: i64) {
    testing::schedule_due_at(db, dsp, rule, &at(due)).unwrap();
    db.schedule_due(dsp).unwrap();
}
/// Adds a part of `kind` that ran to the run of `rule` that was due at `due`.
fn part_ran(db: &Store, dsp: &str, rule: &str, due: i64, kind: &str) {
    let key = format!("schedule:{rule}:{}:part", at(due));
    db.insert_job(dsp, None, &key, kind, 1, &json!({})).unwrap();
    let ran = "UPDATE jobs SET attempt=1,status='succeeded' WHERE idempotency_key=?";
    assert_eq!(db.jobs.exec(ran, [key]).unwrap(), 1);
}
fn timecards() -> Scheduled {
    Scheduled::named("paycom").unwrap()
}
/// Ends whatever run of Timecards is queued.
fn ended(db: &Store) {
    testing::set_status_of_kind(db, timecards().collection.job_kind, "succeeded").unwrap();
}
/// Ends a backup of `of` asked for at `asked`, to `error` or as it succeeds.
fn backed_up(db: &Store, of: &str, asked: i64, error: Option<&str>) {
    let keep = Keep::For(30, KeepUnit::Day);
    let id = history::ask(&db.platform, of, None, None, keep, &[]).unwrap();
    let asked_at = "UPDATE backups SET created_at=? WHERE id=?";
    db.platform.exec(asked_at, params![asked, id]).unwrap();
    match error {
        Some(error) => history::failed(&db.platform, &id, error),
        None => history::succeeded(&db.platform, &id, &[], 0),
    }
    .unwrap();
}
/// Turns Timecards' schedule on or off, as a person does.
fn switch(db: &Store, dsp: &str, enabled: bool) {
    let schedule = db.scheduled_collection(dsp, timecards(), false).unwrap();
    let value = json!({"enabled":enabled,"revision":schedule.revision});
    db.switch_rules(dsp, timecards(), &value).unwrap();
}

/// One thing after another happens at a DSP, each on what the last left.
#[tokio::test]
async fn each_thing_is_listed_while_it_is_broken() {
    let on = platform();
    let noon = on.noon;
    let rule =
        json!([{"collects":"paycom","kind":"times","days":[0,1,2,3,4,5,6],"times":["06:00"]}]);
    let saved = testing::schedule(&on.db, &on.dsp, "paycom", rule).unwrap();
    let rule = saved.rules[0].id.clone().unwrap();
    let unavailable = Code::retryable().next().unwrap().as_str();
    let locked = Code::AccountLocked.as_str();
    /// What happens, how, and what's listed then.
    type Step<'a> = (&'a str, Box<dyn Fn(&Store, &str) + 'a>, &'a [&'a str]);
    let steps: Vec<Step> = vec![
        ("all works", Box::new(|_, _| ()), &[]),
        (
            "Paycom refuses the first password it's given",
            Box::new(|db, dsp| {
                let refused = Some("invalid_credentials");
                stands(db, dsp, paycom::PROVIDER, "error", refused);
                unverified(db, dsp, paycom::PROVIDER);
            }),
            &[],
        ),
        (
            "a run failed and is tried again",
            Box::new(|db, dsp| {
                stands(db, dsp, paycom::PROVIDER, "ready", None);
                collected(db, dsp, "one", Some(unavailable));
            }),
            &[],
        ),
        (
            "its last try failed",
            Box::new(|db, _| {
                db.jobs
                    .exec("UPDATE jobs SET attempt=max_attempts-1,available_at=0", [])
                    .unwrap();
                run(db, Some(unavailable));
            }),
            &["DVIC failed"],
        ),
        (
            "another collection signs in",
            Box::new(|db, dsp| stands(db, dsp, cortex::PROVIDER, "signing_in", None)),
            &["DVIC failed"],
        ),
        (
            "it's collected again",
            Box::new(|db, dsp| {
                stands(db, dsp, cortex::PROVIDER, "ready", None);
                db.insert_job(dsp, None, "two", DVIC, 1, &json!({}))
                    .unwrap();
            }),
            &[],
        ),
        ("that worked", Box::new(|db, _| run(db, None)), &[]),
        (
            "its new password is refused, and a run failed with it",
            Box::new(|db, dsp| {
                collected(db, dsp, "three", Some("invalid_credentials"));
                stands(
                    db,
                    dsp,
                    cortex::PROVIDER,
                    "error",
                    Some("invalid_credentials"),
                );
                unverified(db, dsp, cortex::PROVIDER);
            }),
            &["Cortex error"],
        ),
        (
            "it's signing in again",
            Box::new(|db, dsp| {
                db.insert_job(dsp, None, "four", DVIC, 1, &json!({}))
                    .unwrap();
            }),
            &[],
        ),
        (
            "it needs a person",
            Box::new(|db, dsp| {
                testing::set_status_of_kind(db, DVIC, "succeeded").unwrap();
                stands(db, dsp, cortex::PROVIDER, "error", Some(locked));
            }),
            &["Cortex needs verification"],
        ),
        (
            "a person is verifying it",
            Box::new(|db, dsp| stands(db, dsp, cortex::PROVIDER, "needs_verification", None)),
            &[],
        ),
        (
            "a run is 29 minutes late",
            Box::new(|db, dsp| {
                stands(db, dsp, cortex::PROVIDER, "ready", None);
                testing::schedule_due_at(db, dsp, &rule, &at(noon - 29 * MINUTE)).unwrap();
            }),
            &[],
        ),
        (
            "a run is 31 minutes late",
            Box::new(|db, dsp| {
                testing::schedule_due_at(db, dsp, &rule, &at(noon - 31 * MINUTE)).unwrap();
            }),
            &["Timecards' schedule didn't run"],
        ),
        (
            "Timecard is switched off",
            Box::new(|db, dsp| feature(db, dsp, "timecard", false)),
            &[],
        ),
        (
            "a person turned its schedule off",
            Box::new(|db, dsp| {
                feature(db, dsp, "timecard", true);
                switch(db, dsp, false);
            }),
            &[],
        ),
        (
            "a run has waited 29 minutes in the queue",
            Box::new(|db, dsp| {
                switch(db, dsp, true);
                queued(db, dsp, &rule, noon - 29 * MINUTE);
            }),
            &[],
        ),
        (
            "a run has waited 31 minutes in the queue, but for its part of Cortex's: yesterday's ran",
            Box::new(|db, dsp| {
                ended(db);
                let due = noon - 31 * MINUTE;
                queued(db, dsp, &rule, due);
                part_ran(db, dsp, &rule, due, DVIC);
                let yesterday = due - 24 * HOUR;
                part_ran(db, dsp, &rule, yesterday, timecards().collection.job_kind);
            }),
            &["Timecards' schedule didn't run"],
        ),
        (
            "it ran, and is to be tried again",
            Box::new(|db, _| {
                let ran = "UPDATE jobs SET attempt=1 WHERE status='queued'";
                assert_eq!(db.jobs.exec(ran, []).unwrap(), 1);
            }),
            &[],
        ),
        (
            "a run has waited 32 minutes, but for another part of its own",
            Box::new(|db, dsp| {
                ended(db);
                let due = noon - 32 * MINUTE;
                queued(db, dsp, &rule, due);
                part_ran(db, dsp, &rule, due, timecards().collection.job_kind);
            }),
            &[],
        ),
        (
            "no sign-in worked, a run's or live reads', for 28 minutes, nor this morning",
            Box::new(|db, dsp| {
                ended(db);
                collected(db, dsp, "five", Some("invalid_credentials"));
                for ago in [180, 30, 2] {
                    read_live(db, dsp, noon - ago * MINUTE, false);
                }
                stands(db, dsp, cortex::PROVIDER, "error", Some(unavailable));
                db.collector(dsp, cortex::PROVIDER)
                    .unwrap()
                    .exec(
                        "UPDATE connections SET updated_at=?",
                        [at(noon - 29 * MINUTE)],
                    )
                    .unwrap();
            }),
            &["DVIC failed"],
        ),
        (
            "none worked for half an hour",
            Box::new(|db, dsp| read_live(db, dsp, noon - MINUTE, false)),
            &["Cortex error", "Live routes failing"],
        ),
        (
            "one is kept",
            Box::new(|db, dsp| read_live(db, dsp, noon - MINUTE / 2, true)),
            &["DVIC failed"],
        ),
        (
            "live reads end for the day, with no sign-in since",
            Box::new(|db, dsp| {
                db.jobs
                    .exec(
                        "INSERT INTO live_days(reader,dsp_id,day,started_at,stopped_at) \
                         VALUES ('live_route_data.routes',?,'2026-10-20',0,0)",
                        [dsp],
                    )
                    .unwrap();
            }),
            &["DVIC failed"],
        ),
        (
            "Cortex refuses its password",
            Box::new(|db, dsp| {
                stands(
                    db,
                    dsp,
                    cortex::PROVIDER,
                    "error",
                    Some("invalid_credentials"),
                );
            }),
            &["Cortex error"],
        ),
        (
            "it waits for its next try",
            Box::new(|db, dsp| {
                let waits = Some("attempt_cooldown");
                stands(db, dsp, cortex::PROVIDER, "error", waits);
            }),
            &["Cortex error"],
        ),
        (
            "Cortex is switched off",
            Box::new(|db, dsp| {
                feature(db, dsp, "cortex", false);
            }),
            &[],
        ),
        (
            "its phone is offline",
            Box::new(|db, dsp| {
                db.dsp(dsp)
                    .unwrap()
                    .exec(
                        "INSERT INTO phones_devices(id,name,number,model,app_version,key_sha256,\
                         paired_at,paired_by,last_seen_at) \
                         VALUES ('phone','Dispatch','+15550100001','Pixel','1.0.0','key',0,'',?)",
                        [noon - 31 * MINUTE],
                    )
                    .unwrap();
            }),
            &["Dispatch Phone offline"],
        ),
        (
            "Dispatch Phone is switched off",
            Box::new(|db, dsp| feature(db, dsp, "communications", false)),
            &[],
        ),
        (
            "the DSP is disabled",
            Box::new(|db, dsp| {
                feature(db, dsp, "communications", true);
                testing::set_dsp_status(db, dsp, "suspended").unwrap();
            }),
            &[],
        ),
        (
            "the server failed two requests this hour",
            Box::new(|_, _| {
                for ago in [61, 59, 1] {
                    on.state.faults.note(noon - ago * MINUTE);
                }
            }),
            &["2 server errors in the last hour"],
        ),
    ];
    for (what, happen, words) in steps {
        happen(&on.db, &on.dsp);
        assert_eq!(on.listed(noon).await, words, "{what}");
    }
}

#[tokio::test]
async fn storage_running_low_and_the_servers_own_backup_failing_are_told_of_once() {
    let mut on = platform();
    let noon = on.noon;
    let failed = Some("object_store_unavailable");
    backed_up(&on.db, PLATFORM, 1, failed);
    backed_up(&on.db, PLATFORM, 2, failed);
    assert!(on.listed(noon).await.is_empty(), "nowhere to keep backups");

    let mut config = on.db.config.clone();
    config.backups = Some(BackupStore {
        objects: ObjectStore {
            endpoint: "http://127.0.0.1:9".into(),
            bucket: "backups".into(),
            access_key_id: "id".into(),
            secret_access_key: "secret".into(),
            only: false,
        },
        key: [7; 32],
    });
    on.state = State::new(config).unwrap();
    let backup = "The backup of its own data failed";
    assert_eq!(on.listed(noon + MINUTE).await, [backup]);
    backed_up(&on.db, PLATFORM, 3, None);
    assert!(on.listed(noon + 2 * MINUTE).await.is_empty());
    backed_up(&on.db, PLATFORM, 4, failed);
    backed_up(&on.db, &on.dsp, 5, failed);
    assert!(
        on.listed(noon + 3 * MINUTE).await.is_empty(),
        "it's tried again within the hour"
    );
    backed_up(&on.db, PLATFORM, 6, failed);
    on.free = Some((29 << 30) / 2);
    let storage = "Only 14.5 GiB of storage is available";
    for minute in 4..=6 {
        assert_eq!(on.listed(noon + minute * MINUTE).await, [backup, storage]);
    }
    let emails = on.emails();
    assert_eq!(emails.len(), 1);
    let text = emails[0]["text"].as_str().unwrap();
    for words in [backup, storage] {
        assert!(text.contains(&format!("Dispatch: {words}\n")), "{text}");
    }
    // A DSP's is told of while the server's own can't be read, and that stays as it was.
    on.free = None;
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    for minute in 7..=8 {
        let listed = on.listed(noon + minute * MINUTE).await;
        assert_eq!(listed, [backup, storage, "Paycom error"]);
    }
    assert_eq!(on.emails().len(), 2);
    stands(&on.db, &on.dsp, paycom::PROVIDER, "ready", None);
    on.free = Some(15 << 30);
    assert_eq!(on.listed(noon + 9 * MINUTE).await, [backup]);
}

#[tokio::test]
async fn what_begins_together_is_one_email_and_what_comes_back_is_none() {
    let mut on = platform();
    let noon = on.noon;
    // Put right by the next look, it's listed meanwhile and not emailed.
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    assert_eq!(on.listed(noon - 2 * MINUTE).await, ["Paycom error"]);
    stands(&on.db, &on.dsp, paycom::PROVIDER, "ready", None);
    assert!(on.listed(noon - MINUTE).await.is_empty());

    on.state.faults.note(noon);
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    collected(&on.db, &on.dsp, "one", Some("invalid_credentials"));
    let broken = [
        "1 server error in the last hour",
        "DVIC failed",
        "Paycom error",
    ];
    assert_eq!(on.listed(noon).await, broken);
    assert!(on.emails().is_empty(), "each is only just seen");
    assert_eq!(on.listed(noon + MINUTE).await, broken);
    let emails = on.emails();
    assert_eq!(emails.len(), 1, "one for all three");
    assert_eq!(
        emails[0]["subject"],
        "[Dispatch Dev] 3 problems on Dispatch"
    );
    let text = emails[0]["text"].as_str().unwrap();
    for line in [
        "Dispatch: 1 server error in the last hour\n",
        "Northline Logistics: DVIC failed · Oct 20, 12:00 PM CDT",
        "Northline Logistics: Paycom error · Oct 20, 12:00 PM CDT",
    ] {
        assert!(text.contains(line), "{line} in {text}");
    }

    on.state.faults.note(noon + MINUTE);
    assert_eq!(
        on.listed(noon + 2 * MINUTE).await[0],
        "2 server errors in the last hour"
    );

    // Looked at again by a server started since, and back eleven hours after it ended.
    on.state = State::new(on.db.config.clone()).unwrap();
    assert_eq!(
        on.listed(noon + 3 * MINUTE).await,
        ["DVIC failed", "Paycom error"]
    );
    stands(&on.db, &on.dsp, paycom::PROVIDER, "ready", None);
    assert_eq!(on.listed(noon + 4 * MINUTE).await, ["DVIC failed"]);
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    let back = noon + 4 * MINUTE + 11 * HOUR;
    for now in [back, back + MINUTE] {
        assert_eq!(on.listed(now).await, ["DVIC failed", "Paycom error"]);
    }
    assert_eq!(on.emails().len(), 1, "each was told already");

    // Back once it was let go, it's news again.
    stands(&on.db, &on.dsp, paycom::PROVIDER, "ready", None);
    on.listed(back + 2 * MINUTE).await;
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    let again = back + 2 * MINUTE + 12 * HOUR;
    on.listed(again).await;
    on.listed(again + MINUTE).await;
    let emails = on.emails();
    assert_eq!(emails.len(), 2);
    assert_eq!(
        emails[1]["subject"],
        "[Dispatch Dev] Northline Logistics: Paycom error"
    );

    // An error that comes to need a person is news too.
    let locked = Code::AccountLocked.as_str();
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", Some(locked));
    on.listed(again + 2 * MINUTE).await;
    on.listed(again + 3 * MINUTE).await;
    let emails = on.emails();
    assert_eq!(emails.len(), 3);
    assert_eq!(
        emails[2]["subject"],
        "[Dispatch Dev] Northline Logistics: Paycom needs verification"
    );
}

#[tokio::test]
async fn a_dsp_that_cannot_be_read_keeps_its_list_and_is_told_of_once_it_can() {
    let on = platform();
    let noon = on.noon;
    on.state.faults.note(noon);
    // Its connection reads as none this release knows at the second look.
    for (look, status) in ["error", "unreadable", "error"].into_iter().enumerate() {
        stands(&on.db, &on.dsp, paycom::PROVIDER, status, None);
        assert_eq!(
            on.listed(noon + look as i64 * MINUTE).await,
            ["1 server error in the last hour", "Paycom error"],
            "{status}"
        );
    }
    let emails = on.emails();
    let subjects: Vec<_> = emails.iter().map(|mail| &mail["subject"]).collect();
    assert_eq!(
        subjects,
        [
            "[Dispatch Dev] Dispatch: 1 server error in the last hour",
            "[Dispatch Dev] Northline Logistics: Paycom error",
        ]
    );
}

#[tokio::test(start_paused = true)]
#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
async fn the_server_looks_by_itself_each_minute_from_five_after_it_starts() {
    let on = platform();
    on.state.faults.note(db::now());
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let scheduler = tokio::spawn(jobs::start(on.state.clone(), stopped));
    let started = tokio::time::Instant::now();
    let second = Duration::from_secs(1);
    // The first look lists it, and the next emails it.
    let told = async {
        while on.open().is_empty() {
            tokio::time::sleep(second).await;
        }
        let listed = started.elapsed();
        while on.emails().is_empty() {
            tokio::time::sleep(second).await;
        }
        listed
    };
    let minute = 60 * second;
    let listed = tokio::time::timeout(8 * minute, told).await.unwrap();
    assert!(listed >= 5 * minute, "{listed:?}");
    stop.send_replace(true);
    scheduler.await.unwrap().unwrap();
}
