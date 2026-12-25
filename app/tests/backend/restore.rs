//! Restoring backups from the bucket and the key alone: Dispatch's own data into a root that has
//! none, whatever else of the bucket is damaged, then a DSP into it, or into another platform with
//! a key of its own; and what a restore refuses, leaving what's there as it was.
use dispatch_core::{
    Changes, State,
    accounts::{SessionLifetime, SignIn},
    backups::{PLATFORM, api::types::KeepUnit, history, keeper, restore::restore, schedule::Keep},
    collection::registry::Provider,
    db::{Db, Store},
    foundation::{
        config::{BackupStore, Config, Site},
        crypto,
    },
    testing::{self, dsp_named, objects::Fake},
};
use dispatch_paycom::PROVIDER as PAYCOM;
use rusqlite::params;
use serde_json::{Value, json};
use std::{collections::BTreeMap, path::Path, pin::pin, sync::Arc};

/// A server whose backups go to a stand-in bucket, and Northline Logistics on it: Paycom's login
/// saved, and its member's authenticator app.
struct Server {
    _root: tempfile::TempDir,
    state: Arc<State>,
    bucket: Fake,
    north: String,
    member: String,
}
impl Server {
    async fn start() -> Self {
        crate::install();
        let bucket = Fake::start().await;
        let (root, db) = testing::seeded();
        let north = dsp_named(&db, "Northline Logistics");
        testing::connect(&db, &north, PAYCOM, &login()).unwrap();
        let (member,): (String,) = db
            .dsp(&north)
            .unwrap()
            .one_as(
                "SELECT id FROM users WHERE email='member@dispatch.test'",
                [],
            )
            .unwrap()
            .unwrap();
        let sealed = crypto::encrypt(&db.key, &format!("authenticator:{member}"), &json!("CODE"));
        db.dsp(&north)
            .unwrap()
            .exec(
                "INSERT INTO authenticator_apps(user_id,secret,created_at) VALUES (?,?,1)",
                [&member, &sealed.unwrap()],
            )
            .unwrap();
        let mut config = db.config.clone();
        config.backups = Some(BackupStore {
            objects: bucket.store(),
            key: [7; 32],
        });
        drop(db);
        Self {
            _root: root,
            state: State::new(config).unwrap(),
            bucket,
            north,
            member,
        }
    }
    /// A backup taken of `of`, but for what's `skipped`: its ID.
    async fn taken(&self, of: &str, skipped: &[&str]) -> String {
        let of = of.to_owned();
        let skipped: Vec<String> = skipped.iter().map(|item| (*item).to_owned()).collect();
        let id = self
            .sql(move |db| {
                let keep = Keep::For(30, KeepUnit::Day);
                history::ask(&db.platform, &of, None, None, keep, &skipped).unwrap()
            })
            .await;
        keeper::pass(&self.state, self.state.backups.as_ref().unwrap())
            .await
            .unwrap();
        id
    }
    /// Dispatch's own backup, taken as its night comes: its ID.
    async fn night(&self) -> String {
        let vault = self.state.backups.as_ref().unwrap();
        // The first pass gives it its schedule, whose first run is still to come.
        keeper::pass(&self.state, vault).await.unwrap();
        self.sql(|db| {
            let due = "UPDATE backup_rules SET next_run=1 WHERE dsp_id=?";
            db.platform.exec(due, [PLATFORM]).unwrap()
        })
        .await;
        keeper::pass(&self.state, vault).await.unwrap();
        let taken = "SELECT id FROM backups WHERE dsp_id=? AND status='succeeded'";
        self.sql(move |db| db.platform.one_as::<(String,)>(taken, [PLATFORM]))
            .await
            .unwrap()
            .unwrap()
            .0
    }
    async fn sql<T: Send + 'static>(&self, work: impl FnOnce(&Store) -> T + Send + 'static) -> T {
        let work = |db: &Store| Ok(work(db));
        self.state.write(Changes::Nothing, work).await.unwrap()
    }
    async fn restored(&self, config: &Config, id: &str) -> Result<(), String> {
        restore(config, self.state.backups.as_ref().unwrap(), id)
            .await
            .map_err(|refusal| refusal.0)
    }
    /// The same server on another machine, whose folder in `root` isn't there yet.
    fn elsewhere(&self, root: &tempfile::TempDir) -> Config {
        Config {
            root: root.path().canonicalize().unwrap().join("server"),
            ..self.state.config.clone()
        }
    }
    /// What `db` has of the DSP: its features, its Paycom login, the secret of its member's
    /// authenticator app, and how many of its people's codes are theirs platform-wide.
    fn kept(&self, db: &Store) -> (Vec<String>, Value, Value, i64) {
        let people = db.dsp(&self.north).unwrap();
        let (sealed,): (String,) = people
            .one_as(
                "SELECT secret FROM authenticator_apps WHERE user_id=?",
                [&self.member],
            )
            .unwrap()
            .unwrap();
        (
            db.features(&self.north).unwrap(),
            db.credentials(&self.north, PAYCOM).unwrap(),
            crypto::decrypt(&db.key, &format!("authenticator:{}", self.member), &sealed).unwrap(),
            db.platform
                .count(
                    "SELECT count(*) FROM driver_codes WHERE dsp_id=?",
                    [&self.north],
                )
                .unwrap(),
        )
    }
}
/// Northline's member, signing in.
fn member() -> SignIn {
    SignIn {
        email: "member@dispatch.test".into(),
        password: "Dispatch-demo-2026!".into(),
        ..Default::default()
    }
}
fn login() -> Value {
    json!({"clientCode": "0NLL", "username": "northline", "password": "kept"})
}
/// Every file under `root`, with what it holds.
fn files(root: &Path) -> BTreeMap<std::path::PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in std::fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path));
        } else {
            found.insert(path.clone(), std::fs::read(path).unwrap());
        }
    }
    found
}

#[tokio::test]
async fn a_new_server_gets_the_platform_and_a_dsp_back_from_the_bucket() {
    let server = Server::start().await;
    // The platform's copy of its history is from before the DSP's backup, which leaves Cortex out.
    let platform = server.night().await;
    let north = server.taken(&server.north, &["collector.cortex"]).await;
    let db = Store::open(server.state.config.clone(), server.state.key.clone()).unwrap();
    let before = server.kept(&db);
    drop(db);
    assert!(before.3 > 0);

    let root = tempfile::tempdir().unwrap();
    let config = server.elsewhere(&root);
    // The bucket failing as it's asked for the DSP's backup, which the platform doesn't know, stops
    // the restore before anything is in place, to be run again.
    let keys = server.bucket.keys();
    let described = format!("dsps/{}/backup_manifests/", server.north);
    let described = keys.iter().find(|key| key.starts_with(&described)).unwrap();
    let held = server.bucket.hold(described);
    let stopped = {
        let mut restoring = pin!(server.restored(&config, &platform));
        tokio::select! {
            early = &mut restoring => panic!("it ended without asking: {early:?}"),
            () = held.arrived() => {}
        }
        server.bucket.down(true);
        held.go();
        restoring.await
    };
    assert!(stopped.unwrap_err().contains("run this again"));
    assert!(!config.root.join("data").exists());
    server.bucket.down(false);
    // An entry of the listing that doesn't open keeps nothing else from being restored.
    let listing = format!("platform/backup_listing/{}", "0".repeat(64));
    server.bucket.put(&listing, b"damaged");
    server.restored(&config, &platform).await.unwrap();
    // It starts before its DSPs are back.
    drop(State::new(config.clone()).unwrap());
    server.restored(&config, &north).await.unwrap();

    let state = State::new(config).unwrap();
    assert_eq!(state.key, server.state.key);
    let db = Store::open(state.config.clone(), state.key.clone()).unwrap();
    assert_eq!(server.kept(&db), before);
    let cortex = Provider::all().find(|p| *p != PAYCOM).unwrap();
    assert!(db.collector(&server.north, cortex).is_ok());
    // Both backups are its own again, the DSP's too, to keep and let go of.
    for id in [&platform, &north] {
        let known = db.platform.count(
            "SELECT count(*) FROM backups WHERE id=? AND status='succeeded' \
             AND expires_at IS NOT NULL AND files IS NOT NULL",
            [id],
        );
        assert_eq!(known.unwrap(), 1, "{id}");
    }
    drop(db);
    let site = Site::Dsp("nll".into());
    state
        .login(member(), SessionLifetime::Standard, site)
        .await
        .unwrap();

    // Another platform, with a key of its own, takes the DSP too.
    let (_other, db) = testing::store();
    let other = db.config.clone();
    drop(db);
    server.restored(&other, &north).await.unwrap();
    let state = State::new(other).unwrap();
    assert_ne!(state.key, server.state.key);
    let db = Store::open(state.config.clone(), state.key.clone()).unwrap();
    assert_eq!(server.kept(&db), before);
}

#[tokio::test]
async fn a_restore_refuses_what_it_cant_put_back_whole_and_leaves_whats_there() {
    let server = Server::start().await;
    let config = server.state.config.clone();
    let platform = server.night().await;
    let changed = server.taken(&server.north, &[]).await;
    let refused = async |config: &Config, id: &str, why: &str| {
        let before = files(&config.root);
        let refusal = server.restored(config, id).await.unwrap_err();
        assert!(refusal.contains(why), "{refusal}");
        assert!(files(&config.root) == before, "{why}");
    };
    // What's there already is in the way: the platform, then the DSP's folder.
    let folder = config.root.join("dsps").join(&server.north);
    refused(&config, &platform, "Move it aside").await;
    refused(&config, &changed, &folder.display().to_string()).await;

    // One migrated by a release that has a migration this one doesn't.
    let north = server.north.clone();
    server
        .sql(move |db| {
            let sql = "INSERT INTO schema_migrations(id,name,applied_at) VALUES (9999,'later',1)";
            db.dsp(&north).unwrap().exec(sql, []).unwrap()
        })
        .await;
    let newer = server.taken(&server.north, &[]).await;
    // A file of the other's changed in the bucket.
    let id = changed.clone();
    let object = server
        .sql(move |db| {
            let sql = "SELECT json_extract(value,'$.object') FROM backups,json_each(files) \
                 WHERE backups.id=? AND json_extract(value,'$.path')='data/dispatch.sqlite'";
            let (object,): (String,) = db.platform.one_as(sql, params![id]).unwrap().unwrap();
            object
        })
        .await;
    let key = format!("dsps/{}/backup_files/{object}", server.north);
    let mut bytes = server.bucket.object(&key).unwrap();
    *bytes.last_mut().unwrap() ^= 1;
    server.bucket.put(&key, &bytes);

    let (_other, db) = testing::store();
    let other = db.config.clone();
    drop(db);
    refused(&other, &newer, "newer release").await;
    refused(&other, &changed, "isn't what was backed up").await;
    // A platform without its key, which isn't given another.
    std::fs::remove_file(other.root.join("data/platform/platform.key")).unwrap();
    refused(&other, &changed, "platform.key").await;
}

#[tokio::test]
async fn a_dsp_comes_back_under_its_row_whole_or_not_at_all() {
    let server = Server::start().await;
    let config = server.state.config.clone();
    let dsps = config.root.join("dsps");
    let north = server.north.clone();
    server
        .sql(move |db| {
            let sql = "INSERT INTO slack_workspaces(team_id,name,status,scopes,bot_user_id,app_id,\
                 connected_at) VALUES ('T0NORTH','Northline','connected','','U0BOT','A0APP','')";
            db.dsp(&north).unwrap().exec(sql, []).unwrap();
            let sql = "UPDATE dsps SET status='suspended' WHERE id=?";
            db.platform.exec(sql, [&north]).unwrap()
        })
        .await;
    let backup = server.taken(&server.north, &[]).await;
    // Since then it was enabled, another DSP has its workspace and its people's codes, and work
    // waits for it.
    let north = server.north.clone();
    server
        .sql(move |db| {
            let sql = "UPDATE dsps SET status='active' WHERE id=?";
            db.platform.exec(sql, [&north]).unwrap();
            let sql = "INSERT INTO slack_teams VALUES ('T0NORTH','dsp_other','')";
            db.platform.exec(sql, []).unwrap();
            let sql = "UPDATE driver_codes SET dsp_id='dsp_other' WHERE dsp_id=?";
            db.platform.exec(sql, [&north]).unwrap();
            db.insert_job(&north, None, "waiting", "paycom.collect", 1, &json!({}))
                .unwrap()
        })
        .await;
    std::fs::rename(dsps.join(&server.north), config.root.join("aside")).unwrap();
    let on = |database: fn(&Store) -> &Db, sql: &'static str| {
        server.sql(move |db| database(db).0.execute_batch(sql).unwrap())
    };
    let platform: fn(&Store) -> &Db = |db| &db.platform;
    let jobs: fn(&Store) -> &Db = |db| &db.jobs;
    // The DSP's status and its job's, and whether its folder is there.
    let stands = async || {
        let north = server.north.clone();
        let dsp = "SELECT status FROM dsps WHERE id=?";
        let job = "SELECT status FROM jobs WHERE dsp_id=? AND idempotency_key='waiting'";
        let [dsp, job] = server
            .sql(move |db| {
                [(&db.platform, dsp), (&db.jobs, job)].map(|(db, sql)| {
                    let (status,): (String,) = db.one_as(sql, [&north]).unwrap().unwrap();
                    status
                })
            })
            .await;
        (dsp, job, dsps.join(&server.north).exists())
    };
    let stood = |dsp: &str, job: &str, folder| (dsp.to_owned(), job.to_owned(), folder);
    // Why it can't be set up again, nor its member sign in, if they can't.
    let refusals = async || {
        let north = server.north.clone();
        let set_up = server.sql(move |db| db.provision(&north)).await;
        let site = Site::Dsp("nll".into());
        let signed_in = server
            .state
            .login(member(), SessionLifetime::Standard, site);
        [
            set_up.err().map(|refusal| refusal.code),
            signed_in.await.err().map(|refusal| refusal.code),
        ]
    };
    let unfinished = ["restore_unfinished", "dsp_disabled"].map(|code| Some(code.to_owned()));

    // A code is one person's alone, so it stops, with everything as it was.
    let refusal = server.restored(&config, &backup).await.unwrap_err();
    assert!(refusal.contains("driver code taken"), "{refusal}");
    assert_eq!(stands().await, stood("active", "queued", false));
    // So it does when the database refuses to keep its row, as on a full disk.
    on(
        platform,
        "DELETE FROM driver_codes WHERE dsp_id='dsp_other';
         CREATE TABLE refused(dsp TEXT REFERENCES dsps(id) DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER refusing AFTER UPDATE OF revision ON dsps
             BEGIN INSERT INTO refused VALUES ('nobody'); END",
    )
    .await;
    server.restored(&config, &backup).await.unwrap_err();
    assert_eq!(stands().await, stood("active", "queued", false));
    assert!(!dsps.join(format!("{}.restoring", server.north)).exists());
    // Cut short before that, it's a DSP nobody uses or sets up anew, which another refusal leaves.
    on(
        platform,
        "CREATE TRIGGER stopping BEFORE UPDATE ON dsps WHEN NEW.status='active'
             BEGIN SELECT RAISE(ABORT,'stopped'); END",
    )
    .await;
    server.restored(&config, &backup).await.unwrap_err();
    assert_eq!(stands().await, stood("failed", "queued", false));
    on(platform, "DROP TRIGGER stopping").await;
    server.restored(&config, &backup).await.unwrap_err();
    assert_eq!(stands().await, stood("failed", "queued", false));
    assert_eq!(refusals().await, unfinished);
    on(platform, "DROP TRIGGER refusing; DROP TABLE refused").await;
    // So it is until what waited for it is cancelled, though all else of it is there.
    on(
        jobs,
        "CREATE TRIGGER refusing BEFORE UPDATE ON jobs
             BEGIN SELECT RAISE(ABORT,'refused'); END",
    )
    .await;
    server.restored(&config, &backup).await.unwrap_err();
    assert_eq!(stands().await, stood("failed", "queued", true));
    assert_eq!(refusals().await, unfinished);
    std::fs::rename(dsps.join(&server.north), config.root.join("unfinished")).unwrap();
    on(jobs, "DROP TRIGGER refusing").await;

    server.restored(&config, &backup).await.unwrap();
    assert_eq!(stands().await, stood("suspended", "cancelled", true));
    assert!(!dsps.join(format!("{}.restoring", server.north)).exists());
    // The workspace stays the other's, so the DSP forgets it.
    let db = Store::open(config, server.state.key.clone()).unwrap();
    let north = db.dsp(&server.north).unwrap();
    let kept = north.count("SELECT count(*) FROM slack_workspaces", []);
    assert_eq!(kept.unwrap(), 0);
}
