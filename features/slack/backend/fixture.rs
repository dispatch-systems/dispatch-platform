//! Fixture mode's Slack, in-process, so previews and tests never reach Slack. Installing comes
//! straight back with a code naming the workspace, `fixture:<team>`, which may name what its
//! admin approved, as one that needs updating, `fixture:<team>:<scope>,<scope>`; its tokens name their
//! workspace too, and one whose ID holds `GONE` is refused, as a workspace that removed the app
//! is. Each workspace has the same channels, the bot in `general` and in the private
//! `managers`, and what it joins and leaves is kept for the server's run. Its members are the
//! demo's people, some by another name, with Slackbot, a bot, a guest and someone deactivated;
//! Morgan's profile has a photo of their own, and everyone else's Slack's. Its channels hold a
//! few files, one too large to keep, which download as bytes made up to their size, and a
//! canvas, which downloads as Slack's HTML of it, holding a photo that downloads as a picture;
//! a test edits a workspace's canvas with `edit_canvas`. Jordan sent the app a photo directly.
//! Operations has a logo of its own, which downloads as a picture, and the others Slack's.
//! The bot posts in direct conversations and the channels it's in, under a name and photo of
//! its choosing, showing the files it uploaded, and what it posted is kept for the server's run,
//! which a test reads with `posted`. Requests it sends are signed with a secret the tests share.
use super::slack::{Bytestream, Called, Installed, Tokens};
use super::{app::scopes, storage::workspaces::WorkspaceStore};
use axum::body::Bytes;
use dispatch_core::{
    Error, Result,
    db::{Store, now},
    ensure,
};
use futures_util::{TryStreamExt, stream};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        LazyLock, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// The secret its requests are signed with, which tests sign theirs with too.
pub const SIGNING_SECRET: &str = "fixture-signing-secret";
/// Its workspaces, which installs take in turn: each the first that no DSP has yet.
const TEAMS: &[(&str, &str)] = &[
    ("T0FIXTURE1", "Operations"),
    ("T0FIXTURE2", "Drivers"),
    ("T0FIXTURE3", "Managers"),
];
const GONE: &str = "GONE";
/// Each workspace's channels: its ID, its name, whether it's private, and whether the bot
/// starts in it.
const CHANNELS: &[(&str, &str, bool, bool)] = &[
    ("C0FIXGENERAL", "general", false, true),
    ("C0FIXDISPATCH", "dispatch", false, false),
    ("C0FIXPHOTOS", "photos", false, false),
    ("C0FIXRANDOM", "random", false, false),
    ("G0FIXMANAGERS", "managers", true, true),
];
/// A file in one of its channels.
struct File {
    id: &'static str,
    channel: &'static str,
    /// Who posted it, by their member ID.
    user: &'static str,
    name: &'static str,
    mime: &'static str,
    size: u64,
    /// How Slack keeps it: `hosted` for a file uploaded to Slack.
    mode: &'static str,
}
/// Its channels' files: a photo and a sheet, a video too large to keep, and a canvas.
const FILES: &[File] = &[
    File {
        id: "F0FIXVAN",
        channel: "C0FIXPHOTOS",
        user: "U0FIXOWNER",
        name: "Van 12 damage.jpg",
        mime: "image/jpeg",
        size: 2_048,
        mode: "hosted",
    },
    File {
        id: "F0FIXROUTE",
        channel: "C0FIXDISPATCH",
        user: "U0FIXCASEY",
        name: "Route 4 sheet.pdf",
        mime: "application/pdf",
        size: 4_096,
        mode: "hosted",
    },
    File {
        id: "F0FIXDASHCAM",
        channel: "C0FIXPHOTOS",
        user: "U0FIXCAM",
        name: "Dashcam.mov",
        mime: "video/quicktime",
        size: 150 * 1024 * 1024,
        mode: "hosted",
    },
    File {
        id: CANVAS,
        channel: "C0FIXPHOTOS",
        user: "U0FIXOWNER",
        name: "Write-ups",
        mime: "application/vnd.slack-docs",
        size: 0,
        mode: "quip",
    },
    // The photo in the canvas, in no channel of its own.
    File {
        id: CANVAS_PHOTO,
        channel: "",
        user: "U0FIXOWNER",
        name: "Write-up.png",
        mime: "image/png",
        size: PHOTO.len() as u64,
        mode: "hosted",
    },
    // A photo Jordan sent the app directly, in no channel.
    File {
        id: DM_PHOTO,
        channel: "",
        user: "U0FIXJORDAN",
        name: "Flat tire.png",
        mime: "image/png",
        size: PHOTO.len() as u64,
        mode: "hosted",
    },
];
/// Its canvas, and the photo in it.
pub const CANVAS: &str = "F0FIXCANVAS";
const CANVAS_PHOTO: &str = "F0FIXCANVASPHOTO";
/// The photo someone sent the app directly.
pub const DM_PHOTO: &str = "F0FIXDMPHOTO";
/// The photo: a picture a pixel square.
const PHOTO: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];
/// The canvas as Slack's HTML has it, until a test edits it.
const WRITE_UPS: &str = concat!(
    r#"<div class="quip-canvas-content"><h1 id="temp:C:FIX1">Write-ups</h1>"#,
    r#"<p id="temp:C:FIX2" class="line">Verbal warnings for week 41, signed by "#,
    r#"<a>@U0FIXOWNER</a></p><div class='flexbox'><div class='flexbox-column'>"#,
    r#"<div data-section-style="11" class=''><img src='/collab-slack-blob/FIX9/F0FIXCANVASPHOTO"#,
    r#"?size_name=thumb_1024' id='temp:C:FIX3' alt="_SLACK_FILE_ALT_PLACEHOLDER_F0FIXCANVASPHOTO" "#,
    r#"width='64' height='50'>"#,
    "\u{200B}",
    r#"</img></div></div></div></div>"#,
);
/// Each workspace's canvas as a test edited it last, with when, in seconds.
static EDITED: LazyLock<Mutex<HashMap<String, (String, i64)>>> = LazyLock::new(Default::default);
/// When the canvas was last edited before a test edits it, in seconds: an hour before fixture
/// mode's Slack started.
static MADE: LazyLock<i64> = LazyLock::new(|| now() / 1000 - 60 * 60);
/// The workspace's canvas as Slack has it now, and when it was last edited, in seconds.
fn canvas(team: &str) -> (String, i64) {
    let edited = EDITED.lock().unwrap_or_else(|poison| poison.into_inner());
    edited
        .get(team)
        .cloned()
        .unwrap_or_else(|| (WRITE_UPS.to_owned(), *MADE))
}
/// Edits the workspace's canvas, as someone in Slack would, so it holds `html` from now on.
#[cfg(test)]
pub fn edit_canvas(team: &str, html: &str) {
    let mut edited = EDITED.lock().unwrap_or_else(|poison| poison.into_inner());
    let last = edited.get(team).map_or(*MADE, |(_, at)| *at);
    // Slack keeps edits to the second: each is a second after the last, at least.
    let at = (now() / 1000).max(last + 1);
    edited.insert(team.to_owned(), (html.to_owned(), at));
}
/// Where a fixture file downloads from: `fixture-file:<team>/<file>`.
const DOWNLOAD: &str = "fixture-file:";
/// The file `id`, as `files.info` and `files.list` describe it, posted now: a canvas with when
/// it was last edited, a picture with its size in pixels.
fn file(team: &str, id: &str) -> Option<Value> {
    let file = FILES.iter().find(|file| file.id == id)?;
    let mut described = json!({
        "id": file.id,
        "name": file.name,
        "title": file.name,
        "mimetype": file.mime,
        "filetype": if file.mode == "quip" { "quip" } else { "" },
        "size": file.size,
        "mode": file.mode,
        "user": file.user,
        "created": now() / 1000,
        "channels": [file.channel],
        "url_private_download": format!("{DOWNLOAD}{team}/{}", file.id),
    });
    if file.mode == "quip" {
        described["updated"] = json!(canvas(team).1);
    }
    if file.mime.starts_with("image/") {
        described["original_w"] = json!(1);
        described["original_h"] = json!(1);
    }
    Some(described)
}
/// The bytes of the file `url` names: Slack's HTML of a canvas, the photo's own, or any other's
/// made up to its size.
pub fn download(url: &str) -> Result<Bytestream> {
    let (team, id) = url
        .strip_prefix(DOWNLOAD)
        .and_then(|named| named.split_once('/'))
        .unwrap_or_default();
    let file = FILES
        .iter()
        .find(|file| file.id == id)
        .ok_or_else(|| Error::new("slack_file_gone", 404))?;
    let bytes = match file.id {
        CANVAS => Bytes::from(canvas(team).0),
        CANVAS_PHOTO | DM_PHOTO => Bytes::from_static(PHOTO),
        _ => Bytes::from(vec![b'x'; file.size as usize]),
    };
    Ok(Box::pin(stream::iter([Ok(bytes)])))
}

/// What a fixture member is beside a person.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Person,
    Guest,
    Deactivated,
    Bot,
}
/// One of its members: the workspaces they're in, by their names there, their ID, name, the
/// name they go by when it's another, email address, phone number, whether they gave their
/// profile a photo of their own rather than Slack's, and what they are.
struct User {
    teams: &'static [&'static str],
    id: &'static str,
    name: &'static str,
    goes_by: &'static str,
    email: &'static str,
    phone: &'static str,
    photo: bool,
    kind: Kind,
}
const EVERY: &[&str] = &["Operations", "Drivers", "Managers"];
/// A person of the demo's in `teams`, by their name and email address.
const fn person(
    teams: &'static [&'static str],
    id: &'static str,
    name: &'static str,
    email: &'static str,
) -> User {
    User {
        teams,
        id,
        name,
        goes_by: "",
        email,
        phone: "",
        photo: false,
        kind: Kind::Person,
    }
}
const USERS: &[User] = &[
    User {
        kind: Kind::Person,
        ..person(EVERY, "USLACKBOT", "Slackbot", "")
    },
    User {
        kind: Kind::Bot,
        ..person(EVERY, "U0FIXTUREBOT", "Dispatch Dev", "")
    },
    User {
        goes_by: "Morgan",
        photo: true,
        ..person(
            &["Operations", "Managers"],
            "U0FIXOWNER",
            "Morgan Lane",
            "morgan.lane@example.com",
        )
    },
    person(
        &["Operations", "Drivers"],
        "U0FIXJORDAN",
        "Jordan Ellis",
        "jordan.ellis@example.com",
    ),
    User {
        goes_by: "Cam",
        ..person(
            &["Drivers"],
            "U0FIXCAM",
            "Cameron Hayes",
            "cam.hayes@example.com",
        )
    },
    User {
        phone: "(612) 555-0104",
        ..person(&["Drivers"], "U0FIXCASEY", "Casey Rivera", "")
    },
    User {
        kind: Kind::Guest,
        ..person(
            &["Drivers"],
            "U0FIXDREW",
            "Drew Sullivan",
            "drew.sullivan@example.com",
        )
    },
    User {
        kind: Kind::Deactivated,
        ..person(
            &["Drivers"],
            "U0FIXGONE",
            "Jesse Kline",
            "jesse.kline@example.com",
        )
    },
];
/// The members of the workspace named `workspace`, as `users.list` describes them: each with
/// their photo, the one they gave their profile or else Slack's own, drawn from their initials.
fn users(workspace: &str) -> Vec<Value> {
    let extra = std::env::var("DISPATCH_FIXTURE_EXTRA_SLACK").unwrap_or_default();
    let drivers = extra.lines().take(80).enumerate().map(|(i, name)| {
        json!({
            "id": format!("U0PREVIEW{i:03}"), "deleted": false, "is_bot": false, "is_restricted": false,
            "profile": {"real_name": name, "display_name": "",
                "email": format!("{}@example.com", name.to_lowercase().replace(' ', ".")),
                "phone": "", "is_custom_image": false, "image_512": "", "image_192": ""},
        })
    });
    USERS
        .iter()
        .filter(|user| user.teams.contains(&workspace))
        .map(|user| {
            let (photo, kept) = if user.photo {
                (
                    format!("{AVATARS}{}_512.jpg", user.id),
                    format!("{PICTURES}{}_192.png", user.id),
                )
            } else {
                (
                    format!("{AVATARS}default-avatar_512.png"),
                    format!("{PICTURES}default-avatar_192.png"),
                )
            };
            json!({
                "id": user.id,
                "deleted": user.kind == Kind::Deactivated,
                "is_bot": user.kind == Kind::Bot,
                "is_restricted": user.kind == Kind::Guest,
                "profile": {"real_name": user.name, "display_name": user.goes_by,
                    "email": user.email, "phone": user.phone,
                    "is_custom_image": user.photo, "image_512": photo, "image_192": kept},
            })
        })
        .chain(drivers.filter(|_| workspace == "Drivers"))
        .collect()
}
/// Where its members' photos are, at the size Communications posts under.
const AVATARS: &str = "https://avatars.example.com/fixture/";
/// Where its members' photos are on Slack's own servers, at the size Dispatch keeps a copy of.
const PICTURES: &str = "https://avatars.slack-edge.com/fixture/";
/// The photo a member gave their profile: a figure on teal, 192 pixels square.
const MEMBER_PICTURE: &[u8] = include_bytes!("fixture-member.png");
/// Where Operations' logo is, as a workspace's own is on Slack's servers.
const LOGO: &str = "https://avatars.slack-edge.com/fixture/T0FIXTURE1_132.png";
/// Slack's own logo, which a workspace that gave it none shows.
const SLACKS_LOGO: &str = "https://a.slack-edge.com/80588/img/avatars-teams/ava_0001-132.png";
/// Operations' logo: a box on orange, 132 pixels square.
const LOGO_PICTURE: &[u8] = include_bytes!("fixture-logo.png");
/// The workspace's logo, as `team.info` describes it: Operations' its own, the others' Slack's.
fn icon(team: &str) -> Value {
    if team == TEAMS[0].0 {
        json!({"image_132": LOGO, "image_default": false})
    } else {
        json!({"image_132": SLACKS_LOGO, "image_default": true})
    }
}
/// The picture at `url`: Operations' logo, or the photo of a member who gave their profile one.
pub fn picture(url: &str) -> Result<Vec<u8>> {
    if url == LOGO {
        return Ok(LOGO_PICTURE.to_vec());
    }
    let member = url
        .strip_prefix(PICTURES)
        .and_then(|name| name.strip_suffix("_192.png"))
        .and_then(|id| USERS.iter().find(|user| user.id == id));
    ensure(
        member.is_some_and(|user| user.photo),
        "slack_unreachable",
        502,
    )?;
    Ok(MEMBER_PICTURE.to_vec())
}
/// How long its tokens last, as Slack's rotating tokens do.
const LASTS_MS: i64 = 12 * 60 * 60 * 1000;

/// The workspace an install goes to when it names none: the first no DSP has yet.
pub fn free_team(db: &Store) -> Result<String> {
    for (team, _) in TEAMS {
        if db.slack_team_dsp(team)?.is_none() {
            return Ok((*team).to_owned());
        }
    }
    Err(Error::new("slack_workspace_taken", 409))
}

/// The workspace an install's code names, `fixture:<team>`, its admin approving all the app
/// asks for; or, as one approved before the app asked for more, only what it lists,
/// `fixture:<team>:<scope>,<scope>`.
pub fn install(code: &str) -> Result<Installed> {
    let named = code.strip_prefix("fixture:").unwrap_or_default();
    let (team, approved) = match named.split_once(':') {
        Some((team, listed)) => (team, listed.split(',').map(str::to_owned).collect()),
        None => (
            named,
            scopes().iter().map(|scope| (*scope).to_owned()).collect(),
        ),
    };
    let valid = !team.is_empty()
        && team
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    ensure(valid, "slack_install_failed", 502)?;
    Ok(Installed {
        team: team.to_owned(),
        name: name(team),
        bot_user: "U0FIXTUREBOT".into(),
        app: "A0FIXTURE".into(),
        scopes: approved,
        tokens: tokens(team),
    })
}
pub fn refresh(refresh: &str) -> Result<Tokens> {
    Ok(tokens(workspace(refresh, "fixture-refresh:")?))
}
/// Slack's answer to a call with `args`: the workspace, with its logo, for `team.info`; its
/// members, on one page, for `users.list`; the channels the bot sees, joins, leaves or is asked
/// of for `conversations.*`; a file, or a channel's files, for `files.*`; `ok` to publishing a Home
/// tab; the message posted, for `chat.postMessage`; a file the bot uploads, for
/// `files.getUploadURLExternal` and `files.completeUploadExternal`; and an integration's own
/// answer to a method only it calls. Any other method is a mistake: answering it would hide a call no test or
/// preview tried. A call about a conversation a test slowed (`slow_down`) is asked to wait instead.
pub fn call(token: &str, method: &str, args: &Value) -> Result<Called> {
    #[cfg(test)]
    called(token);
    let team = workspace(token, "fixture-access:")?;
    let asked = args["channel"].as_str().unwrap_or("");
    if let Some(wait) = slowed(team, asked) {
        return Ok(Called::SlowDown(wait));
    }
    Ok(Called::Answered(match method {
        "team.info" => json!({"ok": true, "team": {"id": team, "name": name(team),
            "icon": icon(team)}}),
        "users.list" => json!({
            "ok": true,
            "members": users(&name(team)),
            "response_metadata": {"next_cursor": ""},
        }),
        "conversations.list" => {
            let seen: Vec<Value> = CHANNELS
                .iter()
                .map(|(id, ..)| channel(team, id))
                .filter(|channel| channel["is_private"] == false || channel["is_member"] == true)
                .collect();
            json!({"ok": true, "channels": seen, "response_metadata": {"next_cursor": ""}})
        }
        "conversations.info" => json!({"ok": true, "channel": seen(team, asked)?}),
        "conversations.join" => {
            let found = seen(team, asked)?;
            if found["is_private"] == true {
                return Err(Error::new("slack_refused", 502));
            }
            joined(team, asked, true);
            json!({"ok": true, "channel": channel(team, asked)})
        }
        "conversations.leave" => {
            seen(team, asked)?;
            joined(team, asked, false);
            json!({"ok": true})
        }
        // Any of its members, as Slack describes someone in a channel shared across workspaces.
        "users.info" => {
            let asked = args["user"].as_str().unwrap_or("");
            let found = EVERY
                .iter()
                .flat_map(|workspace| users(workspace))
                .find(|user| user["id"] == asked)
                .ok_or_else(|| Error::new("slack_refused", 502))?;
            json!({"ok": true, "user": found})
        }
        "files.info" => {
            let asked = args["file"].as_str().unwrap_or("");
            let found = file(team, asked).ok_or_else(|| Error::new("slack_file_gone", 404))?;
            json!({"ok": true, "file": found})
        }
        "files.list" => {
            seen(team, asked)?;
            let listed: Vec<Value> = FILES
                .iter()
                .filter(|file| file.channel == asked)
                .filter_map(|listed| file(team, listed.id))
                .collect();
            json!({"ok": true, "files": listed, "paging": {"pages": 1}})
        }
        "views.publish" => json!({"ok": true}),
        "chat.postMessage" => {
            // In a direct conversation, or a channel the bot is in, showing only files the bot
            // finished uploading.
            if !asked.starts_with('D') && seen(team, asked)?["is_member"] != true {
                return Err(Error::new("slack_refused", 502));
            }
            let shown = args["blocks"].as_array().into_iter().flatten();
            let files = shown.filter_map(|block| block["slack_file"]["id"].as_str());
            if !files
                .into_iter()
                .all(|file| uploaded(team, file) == Some(true))
            {
                return Err(Error::new("slack_refused", 502));
            }
            let text = |field: &str| args[field].as_str().map(str::to_owned);
            let posted = Posted {
                text: text("text").unwrap_or_default(),
                username: text("username"),
                icon_url: text("icon_url"),
                blocks: args["blocks"].clone(),
                metadata: args["metadata"].clone(),
            };
            let ts = post(team, asked, posted.clone());
            json!({"ok": true, "channel": asked, "ts": ts, "message": listed(&posted, &ts)})
        }
        // A file the bot uploads, reserved first, sent to where Slack says, then finished.
        "files.getUploadURLExternal" => {
            static FILES: AtomicU64 = AtomicU64::new(0);
            let id = format!("F0FIXUP{:06}", FILES.fetch_add(1, Ordering::Relaxed));
            json!({"ok": true, "file_id": id, "upload_url": format!("{UPLOAD}{team}/{id}")})
        }
        "files.completeUploadExternal" => {
            let listed = args["files"].as_array().into_iter().flatten();
            let ids: Vec<&str> = listed.filter_map(|file| file["id"].as_str()).collect();
            if ids.is_empty() || !ids.iter().all(|id| uploaded(team, id).is_some()) {
                return Err(Error::new("slack_refused", 502));
            }
            let mut uploads = UPLOADS.lock().unwrap_or_else(|poison| poison.into_inner());
            for id in &ids {
                uploads.insert(((*team).to_owned(), (*id).to_owned()), true);
            }
            json!({"ok": true, "files": ids.iter().map(|id| json!({"id": id})).collect::<Vec<_>>()})
        }
        _ => {
            // An integration's own answer, whichever feature's it is.
            for (_, integration) in super::integrations::declared() {
                if let Some(answer) = integration
                    .fixture
                    .and_then(|fixture| fixture(team, method, args))
                {
                    return answer.map(Called::Answered);
                }
            }
            dispatch_core::foundation::observability::event(
                "error",
                "slack.fixture_unanswered",
                json!({"method": method}),
            );
            return Err(Error::new("slack_fixture_unanswered", 500));
        }
    }))
}

/// How long Slack asks the bot to wait before its next call about each conversation, by
/// workspace and conversation: once, as Slack does a bot posting there too fast.
static SLOWED: LazyLock<Mutex<HashMap<(String, String), Duration>>> =
    LazyLock::new(Default::default);
fn slowed(team: &str, channel: &str) -> Option<Duration> {
    SLOWED
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(&(team.to_owned(), channel.to_owned()))
}
/// Has Slack ask the bot to wait `seconds` before calling again, the next time it calls about
/// the workspace's conversation `channel`.
#[cfg(test)]
pub fn slow_down(team: &str, channel: &str, seconds: u64) {
    SLOWED
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(
            (team.to_owned(), channel.to_owned()),
            Duration::from_secs(seconds),
        );
}

/// What a test has happen as fixture mode's Slack is next called with the access token
/// `token`, before it answers: as the platform owner disabling the DSP while a call is under way.
#[cfg(test)]
static ON_CALL: LazyLock<Mutex<HashMap<String, OnCall>>> = LazyLock::new(Default::default);
#[cfg(test)]
type OnCall = Box<dyn FnOnce() + Send>;
#[cfg(test)]
pub fn on_call(token: &str, then: impl FnOnce() + Send + 'static) {
    ON_CALL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert(token.to_owned(), Box::new(then));
}
#[cfg(test)]
fn called(token: &str) {
    let then = ON_CALL
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(token);
    if let Some(then) = then {
        then();
    }
}

/// A message the bot posted: its text, the name and photo it went under in place of the app's,
/// if any, its blocks, and the metadata it carries.
#[derive(Clone, Debug, PartialEq)]
pub struct Posted {
    pub text: String,
    pub username: Option<String>,
    pub icon_url: Option<String>,
    pub blocks: Value,
    pub metadata: Value,
}
/// What the bot posted, in every workspace: each message's workspace, conversation, `ts` and
/// post.
static POSTED: Mutex<Vec<(String, String, String, Posted)>> = Mutex::new(Vec::new());
/// Keeps what the bot posted in the workspace's conversation `channel`: the message's `ts`, as
/// Slack writes one, when it was posted and each unlike the last.
fn post(team: &str, channel: &str, message: Posted) -> String {
    static POSTS: AtomicU64 = AtomicU64::new(0);
    let turn = POSTS.fetch_add(1, Ordering::Relaxed) % 1000;
    let at = now();
    let ts = format!("{}.{:03}{turn:03}", at / 1000, at % 1000);
    let mut posted = POSTED.lock().unwrap_or_else(|poison| poison.into_inner());
    posted.push((team.to_owned(), channel.to_owned(), ts.clone(), message));
    ts
}
/// A message the bot posted, `ts`, as Slack describes one.
fn listed(posted: &Posted, ts: &str) -> Value {
    let mut message = json!({"type": "message", "user": "U0FIXTUREBOT", "bot_id": "B0FIXTURE",
        "text": posted.text, "ts": ts});
    if let Some(username) = &posted.username {
        message["username"] = json!(username);
    }
    if !posted.metadata.is_null() {
        message["metadata"] = posted.metadata.clone();
    }
    message
}
/// What the bot posted in the workspace's conversation `channel`, as Slack lists a
/// conversation's messages: the latest first, each with its metadata. For an integration's
/// fixture that lists one, so what the app posted there is among them.
pub fn history(team: &str, channel: &str) -> Vec<Value> {
    let posted = POSTED.lock().unwrap_or_else(|poison| poison.into_inner());
    posted
        .iter()
        .rev()
        .filter(|(at, sent, ..)| at == team && sent == channel)
        .map(|(_, _, ts, message)| listed(message, ts))
        .collect()
}
/// What the bot posted in the workspace's conversation `channel`, in order.
#[cfg(any(test, feature = "testing"))]
pub fn posted(team: &str, channel: &str) -> Vec<Posted> {
    let posted = POSTED.lock().unwrap_or_else(|poison| poison.into_inner());
    posted
        .iter()
        .filter(|(at, sent, ..)| at == team && sent == channel)
        .map(|(.., message)| message.clone())
        .collect()
}

/// Where a file the bot uploads is sent: `fixture-upload:<team>/<file>`.
const UPLOAD: &str = "fixture-upload:";
/// The files the bot sent, by workspace and file, each with whether it finished uploading.
static UPLOADS: LazyLock<Mutex<HashMap<(String, String), bool>>> = LazyLock::new(Default::default);
/// Whether the bot sent the workspace's file `id`, and finished uploading it: none for one it
/// never sent.
fn uploaded(team: &str, id: &str) -> Option<bool> {
    let uploads = UPLOADS.lock().unwrap_or_else(|poison| poison.into_inner());
    uploads.get(&(team.to_owned(), id.to_owned())).copied()
}
/// Takes a file's bytes the bot sends to `url`, all of them, as Slack would: one sent anywhere
/// it didn't say is refused.
pub async fn upload(url: &str, bytes: Bytestream) -> Result<()> {
    let (team, id) = url
        .strip_prefix(UPLOAD)
        .and_then(|named| named.split_once('/'))
        .ok_or_else(|| Error::new("slack_refused", 502))?;
    bytes
        .try_for_each(|_| async { Ok(()) })
        .await
        .map_err(|_| Error::new("slack_unreachable", 502))?;
    let mut uploads = UPLOADS.lock().unwrap_or_else(|poison| poison.into_inner());
    uploads.insert((team.to_owned(), id.to_owned()), false);
    Ok(())
}

/// Whether the bot is in each channel it joined or left, by workspace and channel.
static MEMBERS: LazyLock<Mutex<HashMap<(String, String), bool>>> = LazyLock::new(Default::default);
fn joined(team: &str, id: &str, member: bool) {
    MEMBERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .insert((team.to_owned(), id.to_owned()), member);
}
/// The workspace's channel `id`, as Slack describes it to the bot.
fn channel(team: &str, id: &str) -> Value {
    let Some((_, name, private, starts)) = CHANNELS.iter().find(|(known, ..)| *known == id) else {
        return Value::Null;
    };
    let member = MEMBERS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .get(&(team.to_owned(), id.to_owned()))
        .copied()
        .unwrap_or(*starts);
    json!({"id": id, "name": name, "is_private": private, "is_member": member})
}
/// The channel `id`, if the bot sees it: any public one, and a private one it's in.
fn seen(team: &str, id: &str) -> Result<Value> {
    let found = channel(team, id);
    let sees = found["is_private"] == false || found["is_member"] == true;
    if found.is_null() || !sees {
        return Err(Error::new("slack_refused", 502));
    }
    Ok(found)
}

fn name(team: &str) -> String {
    TEAMS.iter().find(|(id, _)| *id == team).map_or_else(
        || format!("Workspace {team}"),
        |(_, name)| (*name).to_owned(),
    )
}
/// New tokens for the workspace, `fixture-access:<team>:<turn>`, so each renewal gives others.
fn tokens(team: &str) -> Tokens {
    static TURNS: AtomicU64 = AtomicU64::new(0);
    let turn = TURNS.fetch_add(1, Ordering::Relaxed);
    Tokens {
        access: format!("fixture-access:{team}:{turn}"),
        refresh: Some(format!("fixture-refresh:{team}:{turn}")),
        expires_at: Some(now() + LASTS_MS),
    }
}
/// The workspace a token of `kind` names, unless it is one that removed the app.
fn workspace<'a>(token: &'a str, kind: &str) -> Result<&'a str> {
    token
        .strip_prefix(kind)
        .and_then(|rest| rest.split(':').next())
        .filter(|team| !team.is_empty() && !team.contains(GONE))
        .ok_or_else(|| Error::new("slack_connection_broken", 409))
}
