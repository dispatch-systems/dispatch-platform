use super::{
    Hub,
    calls::{Call, due},
    storage::{HubStore, forget_member},
    sync::{pass, tell, turn},
    tickets, today,
};
use axum::{
    Router,
    body::Bytes,
    extract::State as Shared,
    http::{HeaderMap, StatusCode, Uri},
};
use dispatch_core::{
    Changes, Result, State,
    accounts::{Account, Auth, Context, api::types::PublicUser},
    db::{Store, now},
    foundation::{config::Site, crypto},
    testing,
};
use serde_json::{Value, json};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::Notify;

const SECRET: &str = "a-secret-of-the-hubs";

/// The hub's side: what it was told, and what it answers.
#[derive(Default)]
struct Told {
    heard: Vec<(String, Value)>,
    answers: Option<(u16, Value)>,
    /// The next call is heard, then answered once it's let.
    held: Option<Arc<(Notify, Notify)>>,
}
type There = Arc<Mutex<Told>>;

async fn hears(
    Shared(there): Shared<There>,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> (StatusCode, String) {
    let body = std::str::from_utf8(&body).unwrap();
    let header = |name: &str| headers[name].to_str().unwrap();
    let at = header("x-dispatch-at");
    assert!((now() - at.parse::<i64>().unwrap()).abs() < 60_000);
    assert_eq!(
        header("x-dispatch-signature"),
        crypto::sign(SECRET.as_bytes(), &format!("sync.{at}.{body}"))
    );
    let call = uri.path().strip_prefix("/api/dispatch/").unwrap();
    let (answers, held) = {
        let mut there = there.lock().unwrap();
        there
            .heard
            .push((call.to_owned(), serde_json::from_str(body).unwrap()));
        (there.answers.clone(), there.held.take())
    };
    if let Some(held) = held {
        held.0.notify_one();
        held.1.notified().await;
    }
    let (status, answer) = answers.unwrap_or((200, json!({"state": "linked"})));
    (StatusCode::from_u16(status).unwrap(), answer.to_string())
}

/// The seeded platform with Games on in Northline alone, whose member may play, and its hub.
struct Setup {
    _root: tempfile::TempDir,
    state: Arc<State>,
    there: There,
    hub: Hub,
    dsp: String,
    member: String,
}
async fn setup() -> Setup {
    testing::install(&[], &[&crate::FEATURE]);
    let (root, db) = testing::seeded();
    let dsp = db.dsp_at("nll").unwrap().unwrap().id;
    let member = db
        .members(&dsp)
        .unwrap()
        .into_iter()
        .find(|row| row.email == "member@dispatch.test")
        .unwrap();
    let c = owner(&db, &dsp);
    for each in db.served_ids().unwrap() {
        let on = each == dsp;
        if db.feature_enabled(&each, "games").unwrap() != on {
            db.set_feature(&each, "games", on, &c.auth.user.id).unwrap();
        }
    }
    let c = owner(&db, &dsp);
    allow(&db, &c, member.role_id.as_deref().unwrap(), true);
    testing::set_user_name(&db, Some(&dsp), &member.user_id, "Maria", "Garcia").unwrap();
    let config = db.config.clone();
    drop(db);

    let there = There::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = Hub {
        origin: format!("http://{}", listener.local_addr().unwrap()),
        secret: SECRET.into(),
        live: true,
    };
    let served = Router::new().fallback(hears).with_state(there.clone());
    tokio::spawn(async move { axum::serve(listener, served).await });
    Setup {
        _root: root,
        state: State::new(config).unwrap(),
        there,
        hub,
        dsp,
        member: member.user_id,
    }
}
fn signed_in(user: PublicUser, site: Site) -> Auth {
    Auth {
        account: Account {
            user,
            scope: None,
            site,
        },
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
    }
}
/// The platform owner, in the DSP.
fn owner(db: &Store, dsp: &str) -> Context {
    let user = db.active_platform_owners().unwrap().remove(0);
    let auth = signed_in(user, Site::Admin);
    db.context(&auth, dsp, dispatch_core::tenancy::roles::ACCESS)
        .unwrap()
}
/// The member, as a page of theirs is let in.
fn asking(dsp: &str, member: &str) -> impl Fn(&Store) -> Result<Context> + Clone + use<> {
    let (dsp, member) = (dsp.to_owned(), member.to_owned());
    move |db| {
        let members = db.members(&dsp)?;
        let row = members.into_iter().find(|row| row.user_id == member);
        let row = row.unwrap();
        let user = PublicUser {
            id: row.user_id,
            email: row.email,
            first_name: row.first_name,
            last_name: row.last_name,
            platform_owner: false,
        };
        db.context(
            &signed_in(user, Site::Dsp("nll".into())),
            &dsp,
            "games.play",
        )
    }
}
/// Lets the role play, or no longer.
fn allow(db: &Store, c: &Context, role: &str, may: bool) {
    let role = db.role(&c.dsp.id, role).unwrap();
    let mut permissions = role.permissions.clone();
    permissions.retain(|each| each != "games.play");
    if may {
        permissions.push("games.play".into());
    }
    db.update_role(c, &role.id, &role.name, &permissions)
        .unwrap();
}
impl Setup {
    async fn change(&self, work: impl FnOnce(&Store, &Context) + Send + 'static) {
        let dsp = self.dsp.clone();
        self.state
            .write(Changes::Everything, move |db| {
                work(db, &owner(db, &dsp));
                Ok(())
            })
            .await
            .unwrap();
    }
    async fn deleted(&self) {
        let dsp = self.dsp.clone();
        self.state
            .write(Changes::Everything, move |db| {
                testing::set_dsp_status(db, &dsp, "suspended")?;
                db.delete_dsp(&dsp, "Northline Logistics", &testing::platform_owner(db))
            })
            .await
            .unwrap();
    }
    /// The member opens the hub.
    async fn ticket(&self) -> Result<String> {
        tickets::member(&self.state, &self.hub, asking(&self.dsp, &self.member)).await
    }
    async fn opens(&self) {
        self.ticket().await.unwrap();
    }
    /// Lets the member play, or no longer.
    async fn lets(&self, may: bool) {
        let member = self.member.clone();
        self.change(move |db, c| {
            let members = db.members(&c.dsp.id).unwrap();
            let row = members.into_iter().find(|row| row.user_id == member);
            allow(db, c, &row.unwrap().role_id.unwrap(), may);
        })
        .await;
    }
    async fn tell(&self) -> Result<()> {
        let most = Duration::from_secs(2);
        let turn = turn(&self.dsp, most).await?;
        tell(&self.state, &self.hub, &self.dsp, turn, most)
            .await
            .map(drop)
    }
    /// What `telling` comes to where `work` is done before the hub answers the first it hears.
    async fn meanwhile<T>(
        &self,
        telling: impl Future<Output = T>,
        work: impl Future<Output = ()>,
    ) -> T {
        let held = Arc::new((Notify::new(), Notify::new()));
        self.there.lock().unwrap().held = Some(held.clone());
        let worked = async {
            held.0.notified().await;
            work.await;
            held.1.notify_one();
        };
        tokio::join!(telling, worked).0
    }
    async fn known(&self) -> bool {
        let (dsp, member) = (self.dsp.clone(), self.member.clone());
        self.state
            .read(move |db| db.hub_knows(&dsp, &member))
            .await
            .unwrap()
    }
    /// What a minute's pass says, by address.
    async fn minute(&self) -> Vec<(String, Value)> {
        pass(&self.state, &self.hub).await;
        self.heard()
    }
    fn heard(&self) -> Vec<(String, Value)> {
        std::mem::take(&mut self.there.lock().unwrap().heard)
    }
    fn answers(&self, answers: Option<(u16, Value)>) {
        self.there.lock().unwrap().answers = answers;
    }
    /// What a minute's pass says of the DSP, where that is all it says.
    async fn said(&self) -> Value {
        let mut heard = self.minute().await;
        assert_eq!(heard.len(), 1, "{heard:?}");
        let (call, body) = heard.remove(0);
        assert_eq!(call, "sync");
        body
    }
    fn names(&self) -> Value {
        json!([{"id": self.member, "first": "Maria", "last": "G", "owner": false, "email": null}])
    }
}

#[tokio::test]
async fn the_hub_is_told_of_the_dsps_with_games_on_once_and_of_every_short_code() {
    let at = setup().await;
    let mut heard = at.minute().await;
    assert_eq!(heard.len(), 2, "{heard:?}");
    let (call, codes) = heard.remove(0);
    assert_eq!(
        (call.as_str(), codes),
        ("codes", json!({"codes": ["NLL", "SUM"]}))
    );
    let (call, body) = heard.remove(0);
    assert_eq!(call, "sync");
    assert_eq!(body["dsp"]["id"], at.dsp);
    assert_eq!(body["dsp"]["code"], "NLL");
    assert_eq!(body["dsp"]["name"], "Northline Logistics");
    assert!(body["dsp"]["station"].is_string());
    assert_eq!(body["dsp"]["home"], at.state.config.dsp_url("nll"));
    assert_eq!((&body["on"], &body["members"]), (&json!(true), &json!([])));
    assert!(at.minute().await.is_empty());

    // Taken a day ago, it is said again.
    at.change(|db, _| {
        for table in ["games_hub_dsps", "games_hub_codes"] {
            db.platform
                .exec(
                    &format!("UPDATE {table} SET taken_at=taken_at-86400000"),
                    [],
                )
                .unwrap();
        }
    })
    .await;
    assert_eq!(at.minute().await.len(), 2);
}

#[tokio::test]
async fn whoever_opened_the_hub_is_named_until_they_may_no_longer() {
    let at = setup().await;
    at.minute().await;
    assert!(!at.known().await);
    at.opens().await;
    assert_eq!(at.heard()[0].1["members"], at.names());
    assert!(at.known().await);
    assert!(at.minute().await.is_empty());

    // Renamed, along with their DSP.
    let member = at.member.clone();
    at.change(move |db, c| {
        testing::set_user_name(db, Some(&c.dsp.id), &member, "Mariana", "").unwrap();
        testing::set_dsp(db, &c.dsp.id, "Northline Group", "America/Los_Angeles").unwrap();
    })
    .await;
    let said = at.said().await;
    assert_eq!(said["dsp"]["name"], "Northline Group");
    assert_eq!(said["members"][0]["first"], "Mariana");
    assert_eq!(said["members"][0]["last"], "");

    // Their role plays no longer, and then does again: they are let in afresh.
    at.lets(false).await;
    assert_eq!(at.said().await["members"], json!([]));
    assert!(!at.known().await);
    at.lets(true).await;
    assert!(at.minute().await.is_empty());
    at.opens().await;
    assert_eq!(at.heard()[0].1["members"][0]["id"], at.member);

    // Removed from the DSP, and their account with them.
    let member = at.member.clone();
    at.change(move |db, c| {
        let members = db.members(&c.dsp.id).unwrap();
        let row = members.iter().find(|row| row.user_id == member).unwrap();
        db.set_role(c, &row.id, None).unwrap();
    })
    .await;
    assert_eq!(at.said().await["members"], json!([]));
    assert!(at.minute().await.is_empty());
}

#[tokio::test]
async fn an_owner_is_named_with_their_own_email() {
    let at = setup().await;
    let (tx, rx) = std::sync::mpsc::channel();
    at.change(move |db, c| {
        let user = testing::owner_of(db, &c.dsp.id, "second@example.test", "Olive").unwrap();
        db.hub_arrives(&c.dsp.id, &user).unwrap();
        tx.send(user).unwrap();
    })
    .await;
    let heard = at.minute().await;
    assert_eq!(
        heard[1].1["members"],
        json!([{"id": rx.recv().unwrap(), "first": "Olive", "last": "O", "owner": true,
            "email": "second@example.test"}])
    );
}

#[tokio::test]
async fn games_off_or_a_disabled_dsp_keeps_its_members_and_a_deleted_one_is_gone() {
    let at = setup().await;
    at.minute().await;
    at.opens().await;
    at.heard();

    at.change(|db, c| {
        db.set_feature(&c.dsp.id, "games", false, c.actor())
            .unwrap();
    })
    .await;
    at.answers(Some((200, json!({"state": "off"}))));
    let said = at.said().await;
    assert_eq!(
        (&said["on"], &said["members"]),
        (&json!(false), &at.names())
    );
    // The hub has it as off, so whoever comes first has it told that Games is on again.
    assert!(!at.known().await);
    at.change(|db, c| {
        db.set_feature(&c.dsp.id, "games", true, c.actor()).unwrap();
    })
    .await;
    at.answers(None);
    assert_eq!(at.said().await["on"], true);
    assert!(at.known().await);

    // Disabled, it is as it was, with nothing to say.
    at.change(|db, c| testing::set_dsp_status(db, &c.dsp.id, "suspended").unwrap())
        .await;
    assert!(at.minute().await.is_empty());

    at.deleted().await;
    at.answers(Some((500, json!({}))));
    let codes =
        |heard: &[(String, Value)]| heard.iter().filter(|(call, _)| call == "codes").count();
    let heard = at.minute().await;
    assert_eq!((heard.len(), codes(&heard)), (1, 1), "{heard:?}");
    at.answers(None);
    let heard = at.minute().await;
    assert_eq!((heard.len(), codes(&heard)), (2, 1), "{heard:?}");
    assert_eq!(heard[1].1, json!({"dsp": {"id": at.dsp}, "gone": true}));
    assert!(at.minute().await.is_empty());
}

#[tokio::test]
async fn what_a_hub_that_fails_missed_is_said_once_it_answers() {
    let at = setup().await;
    at.answers(Some((503, json!({"error": "down"}))));
    at.minute().await;
    assert_eq!(at.tell().await.unwrap_err().code, "games_hub_refused");
    at.heard();
    at.answers(None);
    assert_eq!(at.minute().await.len(), 2);
    assert!(at.minute().await.is_empty());

    // Nothing there at all: a pass asks once and leaves the rest for the next.
    let nowhere = Hub {
        origin: "http://127.0.0.1:1".into(),
        secret: SECRET.into(),
        live: true,
    };
    let unreachable = nowhere
        .call(Call::Sync, None, "{}".into(), Duration::from_secs(2))
        .await;
    assert_eq!(unreachable.unwrap_err().code, "games_hub_unreachable");
}

#[tokio::test]
async fn what_the_hub_may_have_taken_without_answering_is_put_right() {
    let at = setup().await;
    at.minute().await;
    at.opens().await;
    at.heard();
    let games = |on| {
        move |db: &Store, c: &Context| {
            db.set_feature(&c.dsp.id, "games", on, c.actor()).unwrap();
        }
    };
    let lost = Some((504, json!({"error": "lost"})));

    // Games off, and on again before a pass gets its answer.
    at.change(games(false)).await;
    at.answers(lost.clone());
    assert_eq!(at.said().await["on"], false);
    at.change(games(true)).await;
    at.answers(None);
    assert!(!at.known().await);
    let said = at.said().await;
    assert_eq!((&said["on"], &said["members"]), (&json!(true), &at.names()));
    assert!(at.known().await);

    // A short code, and then the one it was.
    let code = |code: &'static str| {
        move |db: &Store, c: &Context| {
            db.set_code(&c.dsp.id, code).unwrap();
        }
    };
    at.change(code("nlx")).await;
    at.answers(lost);
    assert_eq!(at.minute().await[0].1["codes"], json!(["NLX", "SUM"]));
    at.change(code("nll")).await;
    at.answers(None);
    let heard = at.minute().await;
    assert_eq!(heard[0].1["codes"], json!(["NLL", "SUM"]));
    assert!(at.minute().await.is_empty());
}

#[tokio::test]
async fn a_dsp_deleted_while_the_hub_first_hears_of_it_is_gone_there_too() {
    let at = setup().await;
    at.meanwhile(at.tell(), at.deleted()).await.unwrap();
    assert_eq!(at.heard()[0].1["dsp"]["id"], at.dsp);
    let heard = at.minute().await;
    assert_eq!(heard[1].1, json!({"dsp": {"id": at.dsp}, "gone": true}));
    assert!(at.minute().await.is_empty());
}

#[tokio::test]
async fn whoever_opens_the_hub_while_it_is_told_they_may_not_is_let_in_after() {
    let at = Arc::new(setup().await);
    at.minute().await;
    at.opens().await;
    at.heard();
    at.lets(false).await;
    let (tx, rx) = tokio::sync::oneshot::channel();
    let returns = async {
        at.lets(true).await;
        assert!(!at.known().await);
        let (there, asks) = (at.clone(), asking(&at.dsp, &at.member));
        let asked = Arc::new(Notify::new());
        let seen = asked.clone();
        let opening = tokio::spawn(async move {
            let asking = move |db: &Store| {
                seen.notify_one();
                asks(db)
            };
            tickets::member(&there.state, &there.hub, asking).await
        });
        asked.notified().await;
        tx.send(opening).unwrap();
    };
    at.meanwhile(at.tell(), returns).await.unwrap();
    rx.await.unwrap().await.unwrap().unwrap();
    let said: Vec<_> = at.heard().into_iter().map(|(_, body)| body).collect();
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[0]["members"], json!([]));
    assert_eq!(said[1]["members"], at.names());
    assert!(at.known().await);
}

#[tokio::test]
async fn everyone_who_first_opens_the_hub_at_once_is_let_in() {
    let at = Arc::new(setup().await);
    let (tx, rx) = std::sync::mpsc::channel();
    at.change(move |db, c| {
        for each in 0..6 {
            let email = format!("player{each}@example.test");
            tx.send(testing::owner_of(db, &c.dsp.id, &email, "Player").unwrap())
                .unwrap();
        }
    })
    .await;
    let mut opening = tokio::task::JoinSet::new();
    for user in rx {
        let (there, asking) = (at.clone(), asking(&at.dsp, &user));
        opening.spawn(async move {
            tickets::member(&there.state, &there.hub, asking)
                .await
                .is_ok()
        });
    }
    assert_eq!(opening.join_all().await, [true; 6]);
    let last = at.heard().pop().unwrap().1;
    assert_eq!(last["members"].as_array().unwrap().len(), 6);
}

#[tokio::test]
async fn whoever_left_and_is_back_once_the_hub_answers_is_told_of_again_first() {
    let at = setup().await;
    let (dsp, member) = (at.dsp.clone(), at.member.clone());
    let left = at.change(move |db, _| forget_member(db, &dsp, &member).unwrap());
    let refused = at.meanwhile(at.ticket(), left).await;
    assert_eq!(
        refused.unwrap_err().admission_origin(),
        Some("games_hub_member_missed")
    );
    assert_eq!(at.heard().len(), 1);
    at.opens().await;
    assert_eq!(at.heard()[0].1["members"], at.names());
    assert!(at.known().await);
}

#[tokio::test]
async fn whoever_is_let_in_no_longer_once_the_hub_answers_gets_nothing() {
    let at = setup().await;
    let refused = at.meanwhile(at.ticket(), at.lets(false)).await;
    assert_eq!(refused.unwrap_err().code, "permission_denied");
    assert_eq!(at.heard()[0].1["members"], at.names());

    at.lets(true).await;
    let day = today::member(&at.state, &at.hub, asking(&at.dsp, &at.member));
    let refused = at.meanwhile(day, at.lets(false)).await;
    assert_eq!(refused.err().unwrap().code, "permission_denied");
}

#[test]
fn a_call_that_keeps_failing_is_logged_every_ten_minutes() {
    let start = Instant::now() + Duration::from_secs(60 * 60);
    let after = |minutes: u64| start + Duration::from_secs(minutes * 60);
    assert!(due(Call::Progress, start));
    assert!(!due(Call::Progress, after(9)));
    assert!(due(Call::Codes, after(9)));
    assert!(due(Call::Progress, after(10)));
}

#[tokio::test]
async fn a_members_day_is_asked_for_once_a_minute_and_only_what_can_be_drawn_is_kept() {
    let at = setup().await;
    let game = |id: &str, color: &str, cover: &str, progress: u32| json!({"id": id, "name": "Wordy", "color": color, "cover": cover, "progress": progress});
    let cover = "data:image/svg+xml,%3Csvg/%3E";
    at.answers(Some((
        200,
        json!({"games": [
            game("wordy", "#111827", cover, 50),
            game("color", "red;}", cover, 50),
            game("cover", "#111827", "https://example.test/cover.svg", 50),
            game("progress", "#111827", cover, 101),
        ], "rank": 3, "of": 12}),
    )));
    let of = |member: &str| today::of(&at.hub, (at.dsp.clone(), member.to_owned()));
    let day = of("one").await;
    assert_eq!(day.games.len(), 1);
    assert_eq!(
        (day.games[0].id.as_str(), day.games[0].progress),
        ("wordy", 50)
    );
    assert_eq!((day.rank, day.of), (Some(3), 12));
    assert_eq!(of("one").await.games.len(), 1);
    assert_eq!(
        at.heard(),
        [("progress".into(), json!({"dsp": at.dsp, "member": "one"}))]
    );

    // A hub without the DSP, or that fails, has nothing to show, and is let be as long.
    for (member, status) in [("two", 404), ("three", 500)] {
        at.answers(Some((status, json!({"error": "no_dsp"}))));
        assert!(of(member).await.games.is_empty());
        assert!(of(member).await.rank.is_none());
        assert_eq!(at.heard().len(), 1);
    }
}

/// Fifty DSPs, each with someone who plays, say nothing when nothing changed.
#[tokio::test]
async fn fifty_dsps_unchanged_say_nothing() {
    let at = setup().await;
    at.change(|db, c| {
        for each in 1..50 {
            let dsp = db
                .new_dsp(
                    &format!("DSP {each}"),
                    "America/Los_Angeles",
                    c.actor(),
                    false,
                )
                .unwrap()
                .id;
            db.set_code(&dsp, &format!("d{each}")).unwrap();
            if !db.feature_enabled(&dsp, "games").unwrap() {
                db.set_feature(&dsp, "games", true, c.actor()).unwrap();
            }
            let player = testing::owner_of(db, &dsp, "player@example.test", "Player").unwrap();
            db.hub_arrives(&dsp, &player).unwrap();
        }
    })
    .await;
    // Every short code, and each DSP with its player.
    let heard = at.minute().await;
    assert_eq!(heard.len(), 51);
    assert_eq!(
        heard
            .iter()
            .filter(|(_, body)| body["members"].as_array().is_some_and(|all| all.len() == 1))
            .count(),
        49
    );
    assert!(at.minute().await.is_empty());
}
