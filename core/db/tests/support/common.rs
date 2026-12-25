//! Core's test support: the registry a test installs, the store it starts from, and what a
//! test may change or read in core's tables, which only core's code runs SQL on. Core's tests
//! reach it as `crate::testing`; every other crate's tests as `dispatch_core::testing`, through
//! the `testing` feature.
use crate::{
    Changes, Error, Result, State,
    collection::{
        api::types::ScheduledCollection,
        browser::{Collected, http::SignedIn},
        readers::Reading,
        registry::Provider,
        schedules::Scheduled,
    },
    db::{self, Migration, Migrations, Store, migrations::Apply, s},
    foundation::{
        clock,
        config::{Config, Environment},
    },
    manifest::{
        self, Agents, Collector, Feature, Keeper, Permission, Registry, Schedules, feature,
        mandatory, optional, perm, registry, schedules,
    },
    server::{cache::DataDomain, operations, startup},
};
use serde_json::Value;
use std::{
    collections::BTreeSet,
    os::unix::fs::PermissionsExt,
    sync::{Arc, Mutex},
};

/// A stand-in for R2, for the tests of what's kept in the object store.
#[path = "objects.rs"]
pub mod objects;

/// Runs `work` as a request's, as the server's middleware runs each request: its database calls
/// may take every slot, and a request's give up with `platform_busy` after two seconds.
pub async fn requested<F: std::future::Future>(work: F) -> F::Output {
    let trace = Arc::new(Mutex::new(
        crate::foundation::observability::RequestContext::default(),
    ));
    crate::foundation::observability::REQUEST_TRACE
        .scope(trace, work)
        .await
}

/// Installs a registry of `collectors` and `features`, what a test needs beside core,
/// unless one holding them is installed already. A test binary holds one registry: core's
/// own tests get core alone, each integration test just what it names, and the app's module
/// tests the app's whole registry, which holds every part they name.
pub fn install(collectors: &[&'static dyn Collector], features: &[&'static Feature]) {
    install_with(None, collectors, features);
}

/// Installs a registry as `install` does, with `agents` as its agents' piece: the MCP's
/// tests install it so.
pub fn install_with(
    agents: Option<&'static Agents>,
    collectors: &[&'static dyn Collector],
    features: &[&'static Feature],
) {
    static INSTALLING: Mutex<()> = Mutex::new(());
    let _one = INSTALLING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let registry = manifest::installed().unwrap_or_else(|| {
        let registry = whole(agents, collectors, features);
        manifest::install(registry);
        registry
    });
    assert!(
        agents.is_none_or(|agents| registry.agents.is_some_and(|a| std::ptr::eq(a, agents))),
        "the installed registry has other agents"
    );
    for collector in collectors {
        assert!(
            registry.collectors.iter().any(|c| c.id() == collector.id()),
            "the installed registry has no {} collector",
            collector.id()
        );
    }
    for feature in features {
        assert!(
            registry.features.iter().any(|f| f.name == feature.name),
            "the installed registry has no {} feature",
            feature.name
        );
    }
}

/// A registry of `agents`, `collectors` and `features`, with a stand-in for what they leave
/// out.
pub fn whole(
    agents: Option<&'static Agents>,
    collectors: &[&'static dyn Collector],
    features: &[&'static Feature],
) -> &'static Registry {
    let mut parts = features.to_vec();
    parts.push(stand_in(agents, collectors, features));
    leak(Registry {
        collectors: leak(collectors.to_vec()),
        features: leak(parts),
        agents,
    })
}

/// What the parts a test names leave a registry without. A registry is whole: each of its
/// collections kept once, and each database's migrations numbered from 1 without a gap, though other owners add
/// some of them. A stand-in takes the place of each missing owner: it keeps nothing, owns
/// no table, and its migrations change nothing. Where no collector is named it adds an account
/// for a DSP to connect, as managing connections exists only while something does.
fn stand_in(
    agents: Option<&'static Agents>,
    collectors: &[&'static dyn Collector],
    features: &[&'static Feature],
) -> &'static Feature {
    let named = Registry {
        collectors: leak(collectors.to_vec()),
        features: leak(features.to_vec()),
        agents,
    };
    let keeps: Vec<&'static dyn Keeper> = collectors
        .iter()
        .flat_map(|collector| collector.collections())
        .filter(|collection| named.keeping(collection.job_kind).is_none())
        .map(|collection| leak::<Unkept>(Unkept(collection.job_kind)) as &'static dyn Keeper)
        .collect();
    let lists = db::CORE_MIGRATIONS
        .iter()
        .chain(
            collectors
                .iter()
                .flat_map(|collector| collector.migrations()),
        )
        .chain(features.iter().flat_map(|feature| feature.migrations))
        .chain(agents.into_iter().flat_map(|agents| agents.migrations));
    let mut missing = Vec::new();
    for kind in named.databases() {
        let ids: BTreeSet<u32> = lists
            .clone()
            .filter(|owned| owned.kind == kind)
            .flat_map(|owned| owned.list.iter().map(|migration| migration.id))
            .collect();
        let gaps: Vec<Migration> = (1..ids.last().copied().unwrap_or(1))
            .filter(|id| !ids.contains(id))
            .map(|id| Migration {
                id,
                name: "stand_in",
                apply: Apply::Sql(""),
            })
            .collect();
        if !gaps.is_empty() {
            missing.push(Migrations {
                kind,
                list: leak(gaps),
            });
        }
    }
    // Running collections, it is switched like any page that does, and owns the permission
    // they run and are scheduled under; else every DSP has it.
    let runs = !keeps.is_empty();
    const COLLECT: &[Permission] = &[perm("stand_in.collect", "Collect Stand-in", 1)];
    leak(Feature {
        switch: if runs {
            optional("stand_in", "Stand-in", &[])
        } else {
            mandatory("stand_in", "Stand-in")
        },
        permissions: if runs { COLLECT } else { &[] },
        dsp_connection: collectors.is_empty(),
        keeps: leak(keeps),
        migrations: leak(missing),
        ..feature("stand_in")
    })
}
/// Keeps a collection of a collector a test names whose own keeper it leaves out.
struct Unkept(&'static str);
impl Keeper for Unkept {
    fn keeps(&self) -> &'static str {
        self.0
    }
    fn permission(&self) -> &'static str {
        "stand_in.collect"
    }
    fn schedules(&self) -> Schedules {
        schedules("stand_in.collect")
    }
    fn publish(&self, _: &Store, _: &str, _: &str, _: Collected) -> Result<()> {
        Err(Error::new("collection_not_kept", 500))
    }
}
fn leak<T: ?Sized>(value: impl Into<Box<T>>) -> &'static T {
    Box::leak(value.into())
}

/// An empty preview platform in a private temporary directory, under the installed registry.
///
/// `Config` has no test constructor, so this is the one place that reads the process
/// environment; everything a test relies on is overridden here.
pub fn store() -> (tempfile::TempDir, Store) {
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut config = Config::load().unwrap();
    config.root = root.path().to_owned();
    config.development = true;
    config.fixture = true;
    config.environment = Environment::Preview;
    config.objects = None;
    config.backups = None;
    let store = startup::prepare_storage(config).unwrap();
    (root, store)
}

/// A platform with its first owner, `owner@example.test`, and the id of their empty DSP.
pub fn bootstrapped() -> (tempfile::TempDir, Store, String) {
    let (root, db) = store();
    let bootstrap = operations::bootstrap(
        &db,
        "owner@example.test",
        "Test",
        "Owner",
        "test-password-long",
    )
    .unwrap();
    let id = s(&bootstrap["dsp"], "id").to_owned();
    (root, db, id)
}

/// A platform holding the development fixtures: Northline Logistics, its owner and a member.
pub fn seeded() -> (tempfile::TempDir, Store) {
    let (root, db) = store();
    operations::seed(&db).unwrap();
    (root, db)
}

/// Pins the day every clock reads as today, wherever it is, for the whole process, as a test
/// server's `DISPATCH_FIXTURE_TODAY` does; none unpins it. A test that pins a day unpins it as it
/// ends.
pub fn pin_today(day: Option<jiff::civil::Date>) {
    clock::pin(day);
}

/// The newest audit events the platform (`None`) or one DSP may see.
pub fn audits(db: &Store, dsp: Option<&str>) -> Result<Value> {
    let mut page = db
        .audit_page(&db::AuditQuery {
            dsp,
            limit: 200,
            ..db::AuditQuery::default()
        })
        .map(|value| serde_json::to_value(value).unwrap())?;
    Ok(page["events"].take())
}

/// The actions of a DSP's audit events that start with `prefix`, oldest first.
pub fn audit_actions(db: &Store, dsp: &str, prefix: &str) -> Vec<String> {
    db.platform
        .all(
            "SELECT action FROM audit WHERE dsp_id=? AND action LIKE ? ORDER BY id",
            [dsp, &format!("{prefix}%")],
        )
        .unwrap()
        .iter()
        .map(|row| s(row, "action").to_owned())
        .collect()
}

/// The id of a user, any one: the first the platform holds.
pub fn a_user(db: &Store) -> String {
    let user = db
        .platform
        .one("SELECT id FROM users LIMIT 1", [])
        .unwrap()
        .unwrap();
    s(&user, "id").to_owned()
}

/// The id of the platform's owner.
pub fn platform_owner(db: &Store) -> String {
    let user = db
        .platform
        .one("SELECT id FROM users WHERE platform_owner=1", [])
        .unwrap()
        .unwrap();
    s(&user, "id").to_owned()
}

/// Adds `first` at `email` to the DSP as one of its owners, as nothing but a test does: with no
/// invitation. Their user ID.
pub fn owner_of(db: &Store, dsp: &str, email: &str, first: &str) -> Result<String> {
    let user = db.create_user(Some(dsp), email, first, "Owner", "test-password-long")?;
    let id = crate::foundation::crypto::id("mem")?;
    db.dsp(dsp)?.exec(
        "INSERT INTO memberships(id,user_id,dsp_id,role,role_id) \
         SELECT ?,?,?,'owner',id FROM roles WHERE dsp_id=? AND system=1",
        [id.as_str(), &user.id, dsp, dsp],
    )?;
    Ok(user.id)
}

/// Sets an account's current name in its directory, as nothing but a test does: no
/// validation or audit. With no DSP, the account is in the platform's directory.
pub fn set_user_name(
    db: &Store,
    dsp: Option<&str>,
    user: &str,
    first: &str,
    last: &str,
) -> Result<()> {
    db.directory(dsp)?.exec(
        "UPDATE users SET first_name=?,last_name=? WHERE id=?",
        [first, last, user],
    )?;
    Ok(())
}

/// Sets an account's status in its directory, as nothing but a test does: no audit,
/// and its sessions and version as they were. With no DSP, the directory is the platform's.
pub fn set_user_status(db: &Store, dsp: Option<&str>, user: &str, status: &str) -> Result<()> {
    db.directory(dsp)?
        .exec("UPDATE users SET status=? WHERE id=?", [status, user])?;
    Ok(())
}

/// Takes platform ownership from an account without deleting or disabling it, as nothing
/// but a test does: no audit or session changes.
pub fn revoke_platform_owner(db: &Store, user: &str) -> Result<()> {
    db.platform
        .exec("UPDATE users SET platform_owner=0 WHERE id=?", [user])?;
    Ok(())
}

/// The ID of the DSP named `name`.
pub fn dsp_named(db: &Store, name: &str) -> String {
    let (id,): (String,) = db
        .platform
        .one_as("SELECT id FROM dsps WHERE name=?", [name])
        .unwrap()
        .expect("a DSP of that name");
    id
}

/// Renames a DSP and moves it to `timezone`, as nothing but a test does: no audit, and
/// its schedules keep their deadlines.
pub fn set_dsp(db: &Store, dsp: &str, name: &str, timezone: &str) -> Result<()> {
    db.platform.exec(
        "UPDATE dsps SET name=?,timezone=? WHERE id=?",
        [name, timezone, dsp],
    )?;
    Ok(())
}

/// Disables a DSP, as `suspended`, or enables it again, as `active`, as nothing but a test
/// does: a permanent one too, with no audit, and its sessions and schedules as they were.
pub fn set_dsp_status(db: &Store, dsp: &str, status: &str) -> Result<()> {
    db.platform
        .exec("UPDATE dsps SET status=? WHERE id=?", [status, dsp])?;
    Ok(())
}

/// Switches a DSP's connection to `provider` on, without checking its credentials.
pub fn enable_connection(db: &Store, dsp: &str, provider: Provider) -> Result<()> {
    db.collector(dsp, provider)?
        .exec("UPDATE connections SET enabled=1", [])?;
    Ok(())
}

/// Switches a DSP's connection to `provider` off, as disabling it leaves it: not connected, at
/// its next revision.
pub fn disable_connection(db: &Store, dsp: &str, provider: Provider) -> Result<()> {
    db.collector(dsp, provider)?.exec(
        "UPDATE connections SET enabled=0,status='not_connected',revision=revision+1",
        [],
    )?;
    Ok(())
}

/// Switches a DSP's connection to `provider` on and ready, as a verified sign-in leaves it.
pub fn ready_connection(db: &Store, dsp: &str, provider: Provider) -> Result<()> {
    db.collector(dsp, provider)?.exec(
        "UPDATE connections SET enabled=1,status='ready',error=NULL",
        [],
    )?;
    Ok(())
}

/// Keeps `credentials` for a DSP's connection to `provider`, sealed as a member's save keeps them,
/// and switches the connection on and ready, as a verified sign-in leaves it: a browser opened
/// for it signs in with them, in fixture mode as their password says.
pub fn connect(db: &Store, dsp: &str, provider: Provider, credentials: &Value) -> Result<()> {
    let area = db.area(dsp, "secrets")?;
    let key = db::key_file(&area.join("vault.key"))?;
    let named = format!("{dsp}:{}:2", provider.id());
    let sealed = crate::foundation::crypto::encrypt(&key, &named, credentials)?;
    db::write_private(
        &area.join(format!("{}.enc", provider.id())),
        sealed.as_bytes(),
    )?;
    ready_connection(db, dsp, provider)
}

/// Saves `session` for a DSP's connection to `provider`, as its last sign-in left it: a job or a
/// live read starts from it with no browser.
pub fn save_session(db: &Store, dsp: &str, provider: Provider, session: &SignedIn) -> Result<()> {
    let revision = db.connection_revision(dsp, provider)?;
    db.save_session(dsp, provider, revision.expect("connected"), session)
}

/// What each hook of `feature`'s live reader is handed as it reads today for a DSP.
pub fn reading(
    state: &Arc<State>,
    db: &Store,
    dsp: &str,
    feature: &'static Feature,
) -> Result<Reading> {
    let timezone = clock::zone(&db.find_dsp(dsp)?.timezone)?;
    Ok(Reading {
        state: state.clone(),
        dsp: dsp.into(),
        day: clock::today(&timezone),
        timezone,
        reader: feature.live_readers[0].id(),
        feature,
    })
}

/// One read a live reader recorded for a DSP.
#[derive(Debug)]
pub struct LiveRead {
    /// When it began.
    pub at: i64,
    /// `kept` or `failed`.
    pub outcome: String,
    /// Why it failed, by its error's code.
    pub code: Option<String>,
    /// What it counted, kept; null for none.
    pub counts: Value,
}
/// The reads the server's live readers recorded for a DSP, oldest first.
pub fn live_reads(db: &Store, dsp: &str) -> Result<Vec<LiveRead>> {
    let reads: Vec<(i64, String, Option<String>, Option<String>)> = db.jobs.query_as(
        "SELECT at,outcome,code,counts FROM live_reads WHERE dsp_id=? ORDER BY at",
        [dsp],
    )?;
    reads
        .into_iter()
        .map(|(at, outcome, code, counts)| {
            Ok(LiveRead {
                at,
                outcome,
                code,
                counts: counts.map_or(Ok(Value::Null), |c| serde_json::from_str(&c))?,
            })
        })
        .collect()
}

/// Sets the revision of a DSP's connection to `provider`, as a credential change does.
pub fn set_connection_revision(
    db: &Store,
    dsp: &str,
    provider: Provider,
    revision: i64,
) -> Result<()> {
    db.collector(dsp, provider)?
        .exec("UPDATE connections SET revision=?", [revision])?;
    Ok(())
}

/// Moves a DSP's connection to `provider` to its next revision, as a credential change does.
pub fn change_connection(db: &Store, dsp: &str, provider: Provider) -> Result<()> {
    db.collector(dsp, provider)?
        .exec("UPDATE connections SET revision=revision+1", [])?;
    Ok(())
}

/// Makes a DSP's schedule next fall due at `deadline`, as one whose time has come or will.
pub fn schedule_due_at(db: &Store, dsp: &str, schedule: &str, deadline: &str) -> Result<()> {
    db.dsp(dsp)?.exec(
        "UPDATE collection_schedules SET next_run=? WHERE id=?",
        [deadline, schedule],
    )?;
    Ok(())
}

/// Saves `rules` as the whole schedule of the collection whose own schedule name is
/// `collection`, as its Collectors page does, and answers it as saved.
pub fn schedule(
    db: &Store,
    dsp: &str,
    collection: &str,
    rules: Value,
) -> Result<ScheduledCollection> {
    let scheduled = Scheduled::named(collection)?;
    let revision = db.scheduled_collection(dsp, scheduled, false)?.revision;
    db.save_rules(
        dsp,
        scheduled,
        &serde_json::json!({"rules": rules, "revision": revision}),
    )?;
    db.scheduled_collection(dsp, scheduled, false)
}

/// Runs a DSP's next queued job as its executor does, `data` what its collector brought: leased to
/// a worker, staged and published by what keeps its collection, and succeeded. Answers its ID.
pub async fn run_job(state: &Arc<State>, dsp: &str, data: Value) -> Result<String> {
    const WORKER: &str = "worker";
    let at = dsp.to_owned();
    let claimed = state
        .write(Changes::Nothing, move |db| {
            db.claim_job(WORKER, |id, _| id == at)
        })
        .await?;
    let job = claimed.ok_or_else(|| Error::new("job_not_found", 404))?;
    let keeper = registry().keeper(job.kind.as_str());
    let collected = Collected { data, scope: None };
    let staged = keeper.stage(state, dsp, &job.id, WORKER, collected).await?;
    let (at, id) = (dsp.to_owned(), job.id.clone());
    let changes = Changes::Domain(at.clone(), DataDomain::collection(job.kind));
    state
        .write(changes, move |db| {
            db.guard(&id, WORKER)?;
            keeper.publish(db, &at, &id, staged)?;
            db.finish(&id, WORKER, None)
        })
        .await?;
    Ok(job.id)
}

/// Sets a job's status, as a worker would leave it.
pub fn set_job_status(db: &Store, job: &str, status: &str) -> Result<()> {
    db.jobs
        .exec("UPDATE jobs SET status=? WHERE id=?", [status, job])?;
    Ok(())
}

/// Sets the status of every job of `kind`.
pub fn set_status_of_kind(db: &Store, kind: &str, status: &str) -> Result<()> {
    db.jobs
        .exec("UPDATE jobs SET status=? WHERE kind=?", [status, kind])?;
    Ok(())
}

/// Sets the status of every job.
pub fn set_every_status(db: &Store, status: &str) -> Result<()> {
    db.jobs.exec("UPDATE jobs SET status=?", [status])?;
    Ok(())
}

/// Dates a job's creation to `created_at`.
pub fn set_job_created(db: &Store, job: &str, created_at: &str) -> Result<()> {
    db.jobs
        .exec("UPDATE jobs SET created_at=? WHERE id=?", [created_at, job])?;
    Ok(())
}

/// Binds a job to the connection revision `revision`, as one queued after that change is.
pub fn set_job_connection_revision(db: &Store, job: &str, revision: i64) -> Result<()> {
    db.jobs.exec(
        "UPDATE jobs SET connection_revision=? WHERE id=?",
        rusqlite::params![revision, job],
    )?;
    Ok(())
}

/// Records finished jobs of `kind` for a DSP, each an id and when it was created and ended, in
/// one transaction, as many workers would have left them.
pub fn finished_jobs(db: &Store, dsp: &str, kind: &str, jobs: &[(String, String)]) -> Result<()> {
    let transaction = db.jobs.0.unchecked_transaction()?;
    for (id, at) in jobs {
        db.jobs.exec(
            "INSERT INTO jobs(id,dsp_id,environment,kind,status,available_at,created_at,completed_at,\
             release,connection_revision,idempotency_key) \
             VALUES (?1,?2,'preview',?3,'succeeded',0,?4,?4,'test',1,?1)",
            rusqlite::params![id, dsp, kind, at],
        )?;
    }
    transaction.commit()?;
    Ok(())
}
