//! What every Slack backend test installs. A test binary holds one registry, so each installs
//! the same: Slack; a stand-in feature with an integration through it, which hears of Slack's
//! events as an integration would and keeps what it heard, and one that starts on, and hears
//! when the DSP's people change; and a stand-in for where a DSP keeps its files, which keeps what's saved and written
//! there in memory, and may disable the DSP as it does. And how a test starts: a platform with one DSP, and its workspaces connected.
use crate::{
    FEATURE,
    api::routes::SETTINGS,
    backend::{fixture, slack::Tokens, storage::workspaces::WorkspaceStore},
};
use dispatch_core::{
    Changes, State,
    accounts::{Context, SessionLifetime, SignIn},
    db::{Store, now},
    foundation::config::Site,
    manifest::{
        Feature, Upkeep,
        events::PeopleChanged,
        exposes::Shown,
        feature,
        integrations::{Heard, Integration, integration},
        optional,
    },
    server::http::upload::UPLOAD_LIMIT,
    testing,
};
use dispatch_documents_contract::{
    Answer, Author, Browsed, Files, Folder, Incoming, NewFolder, Page, Saved,
};
use futures_util::TryStreamExt;
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
};

/// Connects one of the DSP's workspaces, as a test of one starts.
pub use crate::backend::testing::connect;

/// The stand-in's integration: it needs to read files, hears of files shared and of messages
/// written to the app directly, answers fixture mode's Slack for `listening.ping`, a method only
/// it calls, and clears what it keeps of a workspace Slack forgets.
pub const LISTENING: Integration = Integration {
    needs: &["files:read"],
    hears: &["file_shared", "message.im"],
    heard: Some(hear),
    fixture: Some(answer),
    forget: Some(forget),
    ..integration("slack", "listening.files", "Listening")
};
/// Each DSP and workspace whose files the stand-in cleared, in every test.
static FORGOTTEN: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
fn forget(_: &dispatch_core::db::Store, dsp: &str, team: &str) -> dispatch_core::Result<()> {
    let mut kept = FORGOTTEN
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    kept.push((dsp.to_owned(), team.to_owned()));
    Ok(())
}
/// The workspaces of the DSP `dsp` whose files the stand-in cleared.
pub fn forgotten(dsp: &str) -> Vec<String> {
    let kept = FORGOTTEN
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    kept.iter()
        .filter(|(at, _)| at == dsp)
        .map(|(_, team)| team.clone())
        .collect()
}
fn answer(
    team: &str,
    method: &str,
    _: &serde_json::Value,
) -> Option<dispatch_core::Result<serde_json::Value>> {
    (method == "listening.ping").then(|| Ok(serde_json::json!({"ok": true, "team": team})))
}
/// The stand-in's integration that starts on in every workspace, and hears of nothing.
pub const STARTING: Integration = Integration {
    starts_on: true,
    ..integration("slack", "listening.starting", "Starting")
};
/// A feature that works through Slack, on for a test's DSP as every feature is, until a test
/// switches it off.
static LISTENER: Feature = Feature {
    switch: optional("listening", "Listening", &[]),
    depends_on: &["slack"],
    integrations: &[LISTENING, STARTING],
    on: &[dispatch_core::on!(PeopleChanged, people_changed)],
    ..feature("listening")
};
/// A custom integration whose extra permission belongs to one DSP; its event is already
/// subscribed by the shared listener, so it expands no workspace's event delivery.
pub static CUSTOM: Feature = Feature {
    switch: dispatch_core::manifest::custom("dsp42_probe", "Probe", &[]),
    depends_on: &["slack"],
    integrations: &[Integration {
        needs: &["reactions:write"],
        hears: &["file_shared"],
        heard: Some(|_, _| Box::pin(async {})),
        ..integration("slack", "dsp42_probe.reactions", "Reactions")
    }],
    ..feature("dsp42_probe")
}
.registered(Some("dsp42"), "dsp42_probe");
/// Each DSP whose people the stand-in heard changed, in every test, once each time.
static CHANGED: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn people_changed(_: Arc<State>, dsp: String, _: PeopleChanged) -> Upkeep {
    let mut kept = CHANGED.lock().unwrap_or_else(|poison| poison.into_inner());
    kept.push(dsp);
    Box::pin(async {})
}
/// How many times the stand-in heard the DSP `dsp`'s people changed.
pub fn changed(dsp: &str) -> usize {
    let kept = CHANGED.lock().unwrap_or_else(|poison| poison.into_inner());
    kept.iter().filter(|at| *at == dsp).count()
}
/// What the stand-in heard of, in every test: each event's DSP, workspace and kind.
static HEARD: Mutex<Vec<(String, String, String)>> = Mutex::new(Vec::new());
fn hear(_: std::sync::Arc<dispatch_core::State>, heard: Heard) -> Upkeep {
    let mut kept = HEARD.lock().unwrap_or_else(|poison| poison.into_inner());
    kept.push((heard.dsp, heard.account, heard.kind));
    Box::pin(async {})
}
/// What the stand-in heard of from the DSP `dsp`: each event's workspace and kind.
pub fn heard(dsp: &str) -> Vec<(String, String)> {
    let kept = HEARD.lock().unwrap_or_else(|poison| poison.into_inner());
    kept.iter()
        .filter(|(at, _, _)| at == dsp)
        .map(|(_, team, kind)| (team.clone(), kind.clone()))
        .collect()
}

/// A file kept by the stand-in: its DSP, folder, name, length and who it came from.
pub type KeptFile = (String, String, String, usize, Author);
/// Where the stand-in keeps files, in every test.
static KEPT: Mutex<Vec<KeptFile>> = Mutex::new(Vec::new());
/// The folders the stand-in made, in every test: each one's DSP and name.
static MADE: Mutex<Vec<(String, String)>> = Mutex::new(Vec::new());
/// The DSPs whose files the stand-in can't keep for now.
static UNREADY: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// The DSPs the stand-in disables once it keeps a file of theirs.
static DISABLING: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
/// The stand-in for where a DSP keeps its files: every folder whose ID begins `folder-` is one.
pub struct Keeping;
static KEEPING: Keeping = Keeping;
static KEEPER: Feature = Feature {
    switch: optional("keeping", "Keeping", &[]),
    exposes: &[dispatch_core::expose!(
        dyn Files,
        &KEEPING,
        "files",
        "Where the stand-in keeps files.",
        shown,
    )],
    ..feature("keeping")
};
impl Shown for Keeping {
    fn name(&self) -> &'static str {
        "Keeping"
    }
    fn permission(&self) -> &'static str {
        "keeping.use"
    }
}
impl Files for Keeping {
    fn largest(&self) -> u64 {
        UPLOAD_LIMIT
    }
    fn place(&self) -> &'static str {
        "Kept Drive"
    }
    fn refusal(&self, _: &str) -> Option<&'static str> {
        None
    }
    fn unready<'a>(&'a self, _: &'a Arc<State>, dsp: &'a str) -> Answer<'a, Option<String>> {
        let unready = UNREADY.lock().unwrap().contains(dsp);
        Box::pin(async move { Ok(unready.then(|| "Not ready".to_owned())) })
    }
    fn browse<'a>(
        &'a self,
        _: &'a Arc<State>,
        _: &'a str,
        _: Option<&'a str>,
    ) -> Answer<'a, Browsed> {
        Box::pin(async move {
            Ok(Browsed {
                path: Vec::new(),
                folders: Vec::new(),
            })
        })
    }
    fn folder<'a>(
        &'a self,
        _: &'a Arc<State>,
        _: &'a str,
        id: &'a str,
    ) -> Answer<'a, Option<Folder>> {
        Box::pin(async move {
            Ok(id.starts_with("folder-").then(|| Folder {
                id: id.to_owned(),
                name: id.trim_start_matches("folder-").to_owned(),
            }))
        })
    }
    fn create_folder<'a>(
        &'a self,
        _: &'a Arc<State>,
        dsp: &'a str,
        folder: NewFolder<'a>,
    ) -> Answer<'a, Folder> {
        Box::pin(async move {
            let made = (dsp.to_owned(), folder.name.to_owned());
            MADE.lock().unwrap().push(made);
            Ok(Folder {
                id: format!("folder-{}", folder.name),
                name: folder.name.to_owned(),
            })
        })
    }
    fn save<'a>(
        &'a self,
        state: &'a Arc<State>,
        dsp: &'a str,
        folder: &'a str,
        file: Incoming,
    ) -> Answer<'a, Saved> {
        Box::pin(async move {
            let bytes: Vec<u8> = file
                .bytes
                .stream()
                .map_ok(|chunk| chunk.to_vec())
                .try_concat()
                .await?;
            let kept = (
                dsp.to_owned(),
                folder.to_owned(),
                file.name.clone(),
                bytes.len(),
                file.by,
            );
            KEPT.lock().unwrap().push(kept);
            if DISABLING.lock().unwrap().remove(dsp) {
                let at = dsp.to_owned();
                state
                    .write(Changes::Everything, move |db| {
                        testing::set_dsp_status(db, &at, "suspended")
                    })
                    .await?;
            }
            Ok(Saved {
                id: format!("saved-{}", file.name),
                name: file.name.clone(),
                link: format!("https://example.test/{}", file.name),
            })
        })
    }
    fn write<'a>(
        &'a self,
        _: &'a Arc<State>,
        dsp: &'a str,
        folder: &'a str,
        page: Page,
    ) -> Answer<'a, Saved> {
        Box::pin(async move {
            let id = format!("doc-{}", WRITTEN.fetch_add(1, Ordering::Relaxed) + 1);
            let mut pages = PAGES.lock().unwrap();
            pages.push(KeptPage {
                dsp: dsp.to_owned(),
                folder: folder.to_owned(),
                id: id.clone(),
                name: page.name.clone(),
                html: page.html,
                by: page.by,
                writes: 1,
            });
            Ok(Saved {
                link: format!("https://example.test/{id}"),
                id,
                name: page.name,
            })
        })
    }
    fn rewrite<'a>(
        &'a self,
        _: &'a Arc<State>,
        dsp: &'a str,
        id: &'a str,
        page: Page,
    ) -> Answer<'a, Option<Saved>> {
        Box::pin(async move {
            let mut pages = PAGES.lock().unwrap();
            let Some(kept) = pages
                .iter_mut()
                .find(|kept| kept.dsp == dsp && kept.id == id)
            else {
                return Ok(None);
            };
            kept.name = page.name;
            kept.html = page.html;
            kept.by = page.by;
            kept.writes += 1;
            Ok(Some(Saved {
                id: id.to_owned(),
                name: kept.name.clone(),
                link: format!("https://example.test/{id}"),
            }))
        })
    }
    fn remove<'a>(
        &'a self,
        _: &'a Arc<State>,
        _: &'a str,
        _: &'a str,
        _: &'a Author,
    ) -> Answer<'a, bool> {
        Box::pin(async { Ok(false) })
    }
}
/// A page the stand-in keeps as a document: where, as what, who wrote it last, and how often
/// it was written.
#[derive(Clone, Debug)]
pub struct KeptPage {
    pub dsp: String,
    pub folder: String,
    pub id: String,
    pub name: String,
    pub html: String,
    pub by: Author,
    pub writes: usize,
}
/// The pages the stand-in keeps, in every test, and how many it ever wrote.
static PAGES: Mutex<Vec<KeptPage>> = Mutex::new(Vec::new());
static WRITTEN: AtomicUsize = AtomicUsize::new(0);
/// The pages the stand-in keeps for the DSP `dsp`.
pub fn pages(dsp: &str) -> Vec<KeptPage> {
    PAGES
        .lock()
        .unwrap()
        .iter()
        .filter(|kept| kept.dsp == dsp)
        .cloned()
        .collect()
}
/// Takes the DSP's document `id` away, as a member deleting it would.
pub fn delete_page(dsp: &str, id: &str) {
    PAGES
        .lock()
        .unwrap()
        .retain(|kept| !(kept.dsp == dsp && kept.id == id));
}
/// What the stand-in kept for the DSP `dsp`.
pub fn kept(dsp: &str) -> Vec<KeptFile> {
    KEPT.lock()
        .unwrap()
        .iter()
        .filter(|kept| kept.0 == dsp)
        .cloned()
        .collect()
}
/// The names of the folders the stand-in made for the DSP `dsp`.
pub fn made(dsp: &str) -> Vec<String> {
    MADE.lock()
        .unwrap()
        .iter()
        .filter(|(at, _)| at == dsp)
        .map(|(_, name)| name.clone())
        .collect()
}
/// Someone who may manage Northline Logistics' Slack until the workspace `team` next answers,
/// when they are given a role with no permission.
pub async fn demoted_as_slack_answers(state: &Arc<State>, dsp: &str, team: &str) -> Context {
    let tokens = Tokens {
        access: format!("fixture-access:{team}:demoted"),
        refresh: None,
        expires_at: Some(now() + 3_600_000),
    };
    let (at, of, kept) = (dsp.to_owned(), team.to_owned(), tokens.clone());
    state
        .write(Changes::Everything, move |db| {
            testing::owner_of(db, &at, "casey@example.test", "Casey")?;
            testing::owner_of(db, &at, "robin@example.test", "Robin")?;
            db.save_slack_tokens(&at, &of, &kept)
        })
        .await
        .unwrap();
    let site = Site::Dsp("nll".into());
    let sign_in = SignIn {
        email: "robin@example.test".into(),
        password: "test-password-long".into(),
        ..Default::default()
    };
    let signed = state
        .login(sign_in, SessionLifetime::Standard, site.clone())
        .await
        .unwrap();
    let at = dsp.to_owned();
    let robin = state
        .read(move |db| db.context(&db.authenticate(&signed.session, &site)?, &at, SETTINGS.0))
        .await
        .unwrap();
    // Jordan's role holds no permission.
    let (config, key, asked) = (state.config.clone(), state.key.clone(), robin.clone());
    fixture::on_call(&tokens.access, move || {
        let db = Store::open(config, key).unwrap();
        let members = db.members(&asked.dsp.id).unwrap();
        let of = |email: &str| members.iter().find(|m| m.email == email).unwrap();
        let role = of("member@dispatch.test").role_id.as_deref();
        db.set_role(&asked, &of("robin@example.test").id, role)
            .unwrap();
    });
    robin
}
/// Has the stand-in disable the DSP once it keeps the next file of theirs, as the platform
/// owner disabling it while its files are saved.
pub fn disable_on_save(dsp: &str) {
    DISABLING.lock().unwrap().insert(dsp.to_owned());
}
/// Has the stand-in keep the DSP's files, or not for now.
pub fn ready(dsp: &str, ready: bool) {
    let mut unready = UNREADY.lock().unwrap();
    if ready {
        unready.remove(dsp);
    } else {
        unready.insert(dsp.to_owned());
    }
}

/// Installs Slack and the stand-ins.
pub fn install() {
    testing::install(&[], &[&FEATURE, &LISTENER, &KEEPER, &CUSTOM]);
}
/// The development seed, for a test of its own: its DSPs have the same IDs in every test, and
/// the stand-in keeps what each saves by DSP, so a test holds the seed's turn until it ends and
/// starts with the stand-in holding nothing, as `cargo test` runs a program's tests side by side.
pub fn seeded() -> (impl Drop, Store) {
    install();
    let turn = SEEDED.lock().unwrap_or_else(PoisonError::into_inner);
    KEPT.lock().unwrap().clear();
    MADE.lock().unwrap().clear();
    PAGES.lock().unwrap().clear();
    UNREADY.lock().unwrap().clear();
    DISABLING.lock().unwrap().clear();
    let (root, store) = testing::seeded();
    (
        Seeded {
            _root: root,
            _turn: turn,
        },
        store,
    )
}
/// Whose turn at the development seed it is.
static SEEDED: Mutex<()> = Mutex::new(());
/// A test's platform, and its turn at the seed, given up once the platform is gone.
struct Seeded<R> {
    _root: R,
    _turn: MutexGuard<'static, ()>,
}
impl<R> Drop for Seeded<R> {
    fn drop(&mut self) {}
}
/// A platform with one DSP, and its server's state.
pub fn platform() -> (impl Drop, Arc<State>, String) {
    install();
    let (root, store, dsp) = testing::bootstrapped();
    let config = store.config.clone();
    drop(store);
    (root, State::new(config).unwrap(), dsp)
}
