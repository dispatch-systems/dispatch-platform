//! What every Communications backend test installs, and how one starts. A test binary holds one
//! registry, so each installs the same: Slack, Communications, and stand-ins for what other
//! features expose that it reads, which it may not name, each by its contract: who people are
//! (`directory`, always), their routes and each saved day's work phones (`routes`, `driver_routes`
//! while `driving` is on), today's as read live (`live`, `live_route_data` while `live` is on) and
//! the DSP's vans (`fleet`, `amazon_fleet` while `fleet` is on). Each answers what a test says of
//! its DSP, with `know`, `phoned` and `routed`, and nothing else; Routes' fails to read a day while
//! a test says it does (`failing`). A test starts with a platform with one DSP, every feature on
//! for it, and its dispatch phone paired (`phone`), which `texted` and `reported` speak for, with
//! another feature's line beside Dispatch Phone's own to pair a phone to (`phone::FRONT_DESK`); or
//! with one of its fixture workspaces connected too, its members read: the workspace's admin has
//! approved all the app asks for.
mod budget;
mod directory;
mod fleet;
mod live;
mod phone;
mod routes;
pub mod windows;

pub use budget::ReadBudget;
pub use live::{read_live, routed};
pub use phone::{pair_own, pair_to, paired_phone, reported, sent, texted, texted_on};
pub use routes::failing;

use crate::api::types::Message;
use crate::backend::{
    access::Access,
    conversations, model,
    storage::{
        conversations::{Conversation, ConversationStore},
        messages::Written,
    },
    texts::{model::TextConversation, storage::TextStore},
};
use crate::integrations::messages::incoming;
use dispatch_core::{
    State,
    accounts::{Context, SessionLifetime, api::types::PublicUser},
    db::{
        self, Kind, Store,
        migrations::{Apply, Migration},
        now,
    },
    foundation::{clock, config::Site},
    manifest::{
        events,
        people::{Person, PersonRole, Source, SourceInfo},
    },
    server::{cache::Scope, http::route::Dsp},
    settings, testing,
};
use dispatch_routes_contract::{DayPhones, DriverPhone, RouteDataChanged, RouteDay};
use dispatch_slack::{kit::Bot, testing as slack};
use dispatch_vans_contract::Van;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::json;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};

/// Reading the DSP's conversations and answering them.
pub const USE: Dsp = Dsp("communications.use");
/// Dispatch Phone's own line's texting, as its routes let a member in.
pub const OWN: Access = Access {
    grant: USE,
    line: None,
};
/// What the workspace's admin approved: what Slack and Communications ask for.
const APPROVED: &[&str] = &[
    "users:read",
    "users:read.email",
    "chat:write",
    "chat:write.customize",
    "im:history",
    "im:write",
    "files:read",
    "files:write",
    "im:read",
];

/// A platform with one DSP, every feature on for it, its phone paired, and its server's state.
pub fn started() -> (impl Drop, Arc<State>, String) {
    install();
    let (root, store, dsp) = testing::bootstrapped();
    phone::pair(&store, &dsp);
    let config = store.config.clone();
    drop(store);
    (root, State::new(config).unwrap(), dsp)
}
/// Keeps a read of the DSP's in the server's read cache, as Settings keeps its answer, which every
/// write to the DSP's data evicts but reviewed bookkeeping and a collection's live pages: whether
/// it's kept still, once asked, so nothing since wrote to the DSP's data.
pub fn cached(state: &Arc<State>, dsp: &str) -> impl Fn() -> bool + use<> {
    let read = |state: &State, dsp: &str, value: u8| {
        state
            .read_cache
            .read(
                Scope::tenant(settings::CACHED, dsp),
                "kept".into(),
                state.data_revision.load(Ordering::Relaxed),
                || Ok(value),
            )
            .unwrap()
    };
    read(state, dsp, 1);
    let (state, dsp) = (state.clone(), dsp.to_owned());
    move || read(&state, &dsp, 2) == 1
}
/// What `work` comes to, finished while a thread of the test's holds the server's transition lock
/// shared, as a read does: a write, bookkeeping too, waits on it, so finishing proves it took none.
/// One that waits fails the test once ten seconds pass, rather than hanging it.
pub async fn unwritten<T>(state: &Arc<State>, work: impl Future<Output = T>) -> T {
    let (held, holding) = std::sync::mpsc::channel();
    let (release, released) = std::sync::mpsc::channel::<()>();
    let shared = Arc::clone(state);
    let holder = std::thread::spawn(move || {
        let _shared = shared.transition.read().unwrap();
        held.send(()).unwrap();
        let _ = released.recv();
    });
    holding.recv().unwrap();
    let done = tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect("it waited to write");
    drop(release);
    holder.join().unwrap();
    done
}
/// Where the DSP's Slack photos' and files' bytes are kept, made private as Communications makes
/// it.
pub fn files_kept(db: &Store, dsp: &str) -> PathBuf {
    let owner = db::private_dir(&db.area(dsp, "data").unwrap().join("communications")).unwrap();
    db::private_dir(&owner.join("files")).unwrap()
}
/// The DSP's own timezone, and its day today.
pub async fn today(state: &Arc<State>, dsp: &str) -> (TimeZone, Date) {
    let dsp = dsp.to_owned();
    let zone = state
        .read(move |db| clock::zone(&db.find_dsp(&dsp)?.timezone))
        .await
        .unwrap();
    let day = clock::today(&zone);
    (zone, day)
}
/// `hour`:`minute` on `day` in `zone`, in milliseconds.
pub fn at(zone: &TimeZone, day: Date, hour: i8, minute: i8) -> i64 {
    clock::instant(zone, day.at(hour, minute, 0, 0)).unwrap()
}
/// Moves the DSP to `zone`, as its owner might on Settings.
pub async fn moved(state: &Arc<State>, dsp: &str, zone: &TimeZone) {
    let (dsp, zone) = (dsp.to_owned(), zone.clone());
    state
        .run(move |db| {
            let name = db.find_dsp(&dsp)?.name;
            db.keep_dsp_profile(
                &dsp,
                &name,
                zone.iana_name().unwrap_or_default(),
                None,
                None,
            )
        })
        .await
        .unwrap();
}
/// The conversation the text `id` is filed in.
pub async fn filed(state: &Arc<State>, dsp: &str, id: &str) -> TextConversation {
    let (dsp, id) = (dsp.to_owned(), id.to_owned());
    state
        .read(move |db| {
            let text = db.communications_text(&dsp, &id)?.unwrap();
            let conversation = text.conversation.expect("filed");
            Ok(db
                .communications_text_conversation(&dsp, &conversation)?
                .unwrap())
        })
        .await
        .unwrap()
}
/// The route `code` the driver `driver` drove on `day` in the van `vin`, with `stops` stops, half
/// of them done, its wave starting at `wave`.
pub fn route(day: &str, driver: &str, code: &str, vin: &str, stops: i64, wave: i64) -> RouteDay {
    RouteDay {
        day: day.into(),
        driver_id: driver.into(),
        route_code: Some(code.into()),
        status: None,
        progress: None,
        vin: Some(vin.into()),
        wave_start_at: Some(wave),
        planned_departure_at: None,
        departed_at: None,
        first_delivery_at: None,
        last_delivery_at: None,
        session_end_at: None,
        stops,
        stops_completed: stops / 2,
        delivered: 0,
        not_delivered: 0,
        removed: 0,
        breaks_secs: None,
        overtime_secs: None,
        undelivered: Vec::new(),
    }
}

/// A driver Driver Match knows by their ID `id` of the stand-in drivers' source.
pub fn driver(code: &str, name: &str, id: &str) -> Person {
    Person {
        code: code.into(),
        name: name.into(),
        names: vec![name.into()],
        role: PersonRole::Driver,
        title: None,
        ids: BTreeMap::from([(DRIVERS, vec![id.into()])]),
        emails: Vec::new(),
        phones: Vec::new(),
        added_phones: Vec::new(),
        confirmed: true,
        photo: None,
    }
}
/// The van `vin`, named `name`.
pub fn van(vin: &str, name: &str) -> Van {
    Van {
        vin: vin.into(),
        name: Some(name.into()),
        status: "ACTIVE".into(),
        listed: true,
        last_listed: "2026-10-20T04:30:00Z".into(),
    }
}

/// Runs Communications' migrations `ids` over the DSP's database, as its manifest declares them,
/// as the runner runs those a database hasn't recorded: a server starting on a newer build.
pub fn migrate(db: &Store, dsp: &str, ids: &[u32]) {
    let database = db.dsp(dsp).unwrap();
    let migrations = crate::FEATURE
        .own_migrations
        .iter()
        .find(|migrations| migrations.kind == Kind::DSP)
        .expect("Communications declares DSP migrations");
    for id in ids {
        let declared: &Migration = migrations
            .list
            .iter()
            .find(|migration| migration.id == *id)
            .unwrap();
        match declared.apply {
            Apply::Sql(sql) => database.0.execute_batch(sql).unwrap(),
            Apply::Code(code) => code(&database).unwrap(),
        }
    }
}
/// Installs Slack, Communications and the stand-ins.
pub fn install() {
    testing::install(
        &[],
        &[
            &dispatch_slack::FEATURE,
            &crate::FEATURE,
            &directory::NAMING,
            &routes::DRIVING,
            &live::LIVE,
            &fleet::FLEET,
            &phone::FRONT_DESK,
        ],
    );
}
/// A platform with one DSP, its phone paired, and its server's state, with the DSP's workspace
/// `team` connected and its members read.
pub async fn connected(team: &str) -> (impl Drop, Arc<State>, Bot) {
    install();
    let (root, store, dsp) = testing::bootstrapped();
    phone::pair(&store, &dsp);
    let config = store.config.clone();
    drop(store);
    let state = State::new(config).unwrap();
    let bot = workspace(&state, &dsp, team).await;
    (root, state, bot)
}
/// Connects the DSP's workspace `team`, its admin having approved all the app asks for, and
/// reads its members.
pub async fn workspace(state: &Arc<State>, dsp: &str, team: &str) -> Bot {
    let bot = slack::connect(state, dsp, team, APPROVED).await;
    slack::read_members(&bot).await.unwrap();
    bot
}
/// Someone at the DSP acting with Communications, named `first` `last`, with the email address
/// `email`, in the platform owner's session.
pub async fn member(
    state: &Arc<State>,
    dsp: &str,
    first: &str,
    last: &str,
    email: &str,
) -> Context {
    let raw = state
        .login(
            dispatch_core::accounts::SignIn {
                email: "owner@example.test".into(),
                password: "test-password-long".into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap()
        .session;
    let (dsp, first, last, email) = (
        dsp.to_owned(),
        first.to_owned(),
        last.to_owned(),
        email.to_owned(),
    );
    state
        .read(move |db| {
            let mut c = db.context(&db.authenticate(&raw, &Site::Admin)?, &dsp, USE.0)?;
            c.acting = PublicUser {
                id: c.acting.id,
                email,
                first_name: first,
                last_name: last,
                platform_owner: false,
            };
            Ok(c)
        })
        .await
        .unwrap()
}
/// The workspace `team`'s member `user` writing `text` to the app, as Slack tells of it.
pub async fn writes(state: &Arc<State>, dsp: &str, team: &str, user: &str, text: &str) {
    let event = json!({"type": "message", "channel_type": "im", "channel": format!("D{}", &user[1..]),
        "user": user, "text": text, "ts": model::ts(now())});
    incoming::heard(state, dsp, team, &event).await.unwrap();
}
/// A message the fixture workspace's member `U0JORDAN` wrote at `at`, in milliseconds.
pub fn written(ts: &str, at: i64, text: &str) -> Written {
    Written {
        team: "T0FIXTURE1".into(),
        user: "U0JORDAN".into(),
        channel: "D0JORDAN".into(),
        name: "Jordan Ellis".into(),
        ts: ts.into(),
        thread_ts: None,
        text: text.into(),
        at,
        edited_at: None,
        files: Vec::new(),
    }
}
/// The conversation's messages, as the page reads them.
pub async fn messages(state: &Arc<State>, dsp: &str, conversation: &str) -> Vec<Message> {
    let (shared, dsp, conversation) = (state.clone(), dsp.to_owned(), conversation.to_owned());
    state
        .read(move |db| Ok(conversations::opened(db, &shared, &dsp, &conversation, None)?.messages))
        .await
        .unwrap()
}
/// The conversation with the workspace `team`'s member `user`.
pub async fn conversation_with(
    state: &Arc<State>,
    dsp: &str,
    team: &str,
    user: &str,
) -> Option<Conversation> {
    let (dsp, team, user) = (dsp.to_owned(), team.to_owned(), user.to_owned());
    state
        .read(move |db| db.communications_conversation_with(&dsp, &team, &user))
        .await
        .unwrap()
}

/// The source whose IDs name the stand-ins' drivers.
pub const DRIVERS: Source = Source::new(&SourceInfo {
    id: "drivers",
    label: "Drivers",
    order: 90,
});

/// What a stand-in knows of each DSP, by its ID: nothing until a test says.
struct Known<T>(Mutex<BTreeMap<String, T>>);
impl<T: Default> Known<T> {
    const fn new() -> Self {
        Self(Mutex::new(BTreeMap::new()))
    }
    /// What it knows of the DSP `dsp`, to read or change.
    fn of<R>(&self, dsp: &str, with: impl FnOnce(&mut T) -> R) -> R {
        let mut known = self.0.lock().unwrap_or_else(|poison| poison.into_inner());
        with(known.entry(dsp.to_owned()).or_default())
    }
}

/// Has the stand-ins answer, for the DSP `dsp`, who `people` are, their `routes`, and its `vans`,
/// letting go of the DSP's cached reads, as who everyone is, so the next reads them anew.
pub fn know(state: &State, dsp: &str, people: Vec<Person>, routes: Vec<RouteDay>, vans: Vec<Van>) {
    directory::know(dsp, people);
    routes::know(dsp, routes);
    fleet::know(dsp, vans);
    state.changed(Some(dsp));
}
/// Has the stand-ins answer each driver's latest work phone: live route data's of its live day
/// `live_day`, if it holds one, and each saved day's, any other day not collected; then says, as
/// Routes does, of which days the route data changed: the live day it held before, as emptying it
/// does, the one it holds now, and each saved one.
pub async fn phoned(
    state: &Arc<State>,
    dsp: &str,
    live_day: Option<&str>,
    live: Vec<DriverPhone>,
    saved: Vec<(String, DayPhones)>,
) {
    let before = live::read_live(dsp, live_day, live);
    let changed: BTreeSet<String> = before
        .into_iter()
        .chain(live_day.map(str::to_owned))
        .chain(saved.iter().map(|(day, _)| day.clone()))
        .collect();
    routes::save(dsp, saved);
    for day in changed {
        events::publish(state, dsp, RouteDataChanged { day }).await;
    }
}
/// Each driver's latest work phone of a day, `phones` each a driver's ID and its ten digits, as
/// Routes reads them: `shared` where it's another driver's too.
pub fn phones(phones: &[(&str, &str)]) -> Vec<DriverPhone> {
    let drivers = |phone: &str| phones.iter().filter(|(_, other)| *other == phone).count();
    (phones.iter())
        .map(|(driver, phone)| DriverPhone {
            driver_id: (*driver).to_owned(),
            phone: (*phone).to_owned(),
            shared: drivers(phone) > 1,
        })
        .collect()
}
/// `day` saved, with each driver's latest work phone `of`, as `phones` has them.
pub fn saved(day: impl ToString, of: &[(&str, &str)]) -> (String, DayPhones) {
    (day.to_string(), DayPhones::Read(phones(of)))
}
/// Switches `feature`, a stand-in as `driving` or `fleet`, or Communications, on or off for the DSP.
pub async fn switch(state: &Arc<State>, dsp: &str, feature: &'static str, on: bool) {
    let dsp = dsp.to_owned();
    state
        .run(move |db| {
            let owner = testing::a_user(db);
            db.set_feature(&dsp, feature, on, &owner).map(drop)
        })
        .await
        .unwrap();
}
