//! What's broken, as a look finds it at a DSP that collects from Paycom and Cortex, reads its
//! routes live and has a phone: each thing listed while it's wrong and gone once it isn't, and
//! emailed to the platform's owners once as the next look still finds it. The server looks by
//! itself.
use dispatch_core::{
    Code, State,
    collection::{jobs, registry::Provider, schedules::Scheduled},
    db::{self, Store, at},
    foundation::{clock, crypto},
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
}
/// A DSP whose services are connected and have worked, with every feature on.
fn platform() -> Platform {
    crate::install();
    let (root, db, dsp) = testing::bootstrapped();
    testing::set_dsp(&db, &dsp, "Northline Logistics", "America/Chicago").unwrap();
    db.enable_all_features(&dsp).unwrap();
    let owner = testing::platform_owner(&db);
    db.set_feature(&dsp, "live_route_data", true, &owner)
        .unwrap();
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
    }
}
impl Platform {
    /// What a look at `now` leaves listed.
    async fn listed(&self, now: i64) -> Vec<String> {
        look(&self.state, now).await.unwrap();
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
/// Ends whatever run of Timecards is queued.
fn ended(db: &Store) {
    let timecards = Scheduled::named("paycom").unwrap().collection.job_kind;
    testing::set_status_of_kind(db, timecards, "succeeded").unwrap();
}
/// Turns Timecards' schedule on or off, as a person does.
fn switch(db: &Store, dsp: &str, enabled: bool) {
    let timecards = Scheduled::named("paycom").unwrap();
    let revision = db
        .scheduled_collection(dsp, timecards, false)
        .unwrap()
        .revision;
    let value = json!({"enabled":enabled,"revision":revision});
    db.switch_rules(dsp, timecards, &value).unwrap();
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
            "a run failed and is tried again",
            Box::new(|db, dsp| collected(db, dsp, "one", Some(unavailable))),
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
            "the next worked",
            Box::new(|db, dsp| {
                stands(db, dsp, cortex::PROVIDER, "ready", None);
                collected(db, dsp, "two", None);
            }),
            &[],
        ),
        (
            "a sign-in failed, and a run with it",
            Box::new(|db, dsp| {
                collected(db, dsp, "three", Some("invalid_credentials"));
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
            "a person turned its schedule off",
            Box::new(|db, dsp| switch(db, dsp, false)),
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
            "a run has waited 31 minutes in the queue",
            Box::new(|db, dsp| {
                ended(db);
                queued(db, dsp, &rule, noon - 31 * MINUTE);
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
            "no sign-in worked, a run's or live reads', for 29 minutes, nor this morning",
            Box::new(|db, dsp| {
                ended(db);
                collected(db, dsp, "five", Some("invalid_credentials"));
                for ago in [180, 31, 2] {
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
                let owner = testing::platform_owner(db);
                db.set_feature(dsp, "cortex", false, &owner).unwrap();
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
            "the DSP is disabled",
            Box::new(|db, dsp| testing::set_dsp_status(db, dsp, "suspended").unwrap()),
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
async fn what_begins_together_is_one_email_and_what_comes_back_is_none() {
    let mut on = platform();
    let noon = on.noon;
    // Put right by the next look, it's listed meanwhile and never emailed.
    stands(&on.db, &on.dsp, cortex::PROVIDER, "error", None);
    assert_eq!(on.listed(noon - 2 * MINUTE).await, ["Cortex error"]);
    stands(&on.db, &on.dsp, cortex::PROVIDER, "ready", None);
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

    // Looked at again by a server started since, and back eleven hours after it ended.
    on.state = State::new(on.db.config.clone()).unwrap();
    assert_eq!(
        on.listed(noon + 2 * MINUTE).await,
        ["DVIC failed", "Paycom error"]
    );
    stands(&on.db, &on.dsp, paycom::PROVIDER, "ready", None);
    assert_eq!(on.listed(noon + 3 * MINUTE).await, ["DVIC failed"]);
    stands(&on.db, &on.dsp, paycom::PROVIDER, "error", None);
    let back = noon + 3 * MINUTE + 11 * HOUR;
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

#[tokio::test(start_paused = true)]
async fn the_server_looks_by_itself_from_five_minutes_after_it_starts() {
    let on = platform();
    on.state.faults.note(db::now());
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let scheduler = tokio::spawn(jobs::start(on.state.clone(), stopped));
    let started = tokio::time::Instant::now();
    let looked = async {
        while on.open().is_empty() {
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    let minute = Duration::from_secs(60);
    tokio::time::timeout(7 * minute, looked).await.unwrap();
    assert!(started.elapsed() >= 5 * minute, "{:?}", started.elapsed());
    assert_eq!(on.open(), ["1 server error in the last hour"]);
    stop.send_replace(true);
    scheduler.await.unwrap().unwrap();
}
