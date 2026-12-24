//! What Slack sends Dispatch: its events, and what people do with the app's buttons, forms and
//! shortcuts. Slack signs each request with the app's signing secret, which only it and the
//! server hold, and names the workspace it came from, which is how a request finds its DSP:
//! nothing anyone writes in Slack chooses one. Slack waits three seconds for an answer, so
//! Dispatch answers at once and does the work after, but for the app's removal from a
//! workspace or its tokens' revocation there: those are kept first, and a failure answered as
//! one, so Slack sends them again. Work done after that fails is tried again soon, a few times,
//! then left to the passes that catch up on what was missed.
//!
//! Each kind of event and interaction has its line in a routing table below, `on_event` or
//! `on_interaction`, which hands it to the module that handles it, with the bot in its
//! workspace. An event's kind is the name the app is told of it by, in `app::EVENTS` or an
//! integration's `hears`.
use super::{
    app::{EVENTS_PATH, INTERACTIONS_PATH},
    bot::Bot,
    connection, home, integrations, members, messages,
    slack::Slack,
    storage::workspaces::WorkspaceStore,
    work,
};
use axum::{
    body::Bytes,
    extract::Request,
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use dispatch_core::{
    Changes, Error, Result, State,
    db::now,
    foundation::{crypto, observability},
    server::http::{input::Reply, middleware},
};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use sha2::Sha256;
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock, Mutex, MutexGuard},
};

/// What each event the app is told of does, by its kind, for a workspace Dispatch acts in: what
/// Slack itself does, then what the integrations on there that hear of it do, and then what
/// Slack does with one none of them heard of; `again` once it failed before. An event added to
/// `app::EVENTS` is handled here.
async fn on_event(bot: &Bot, event: &Value, again: bool) -> Result<()> {
    let kind = kind(event);
    match kind {
        "app_home_opened" => home::opened(bot, event).await?,
        "team_join" | "user_change" => members::told(bot, event, again).await?,
        _ => {}
    }
    if integrations::heard(bot, kind, event).await? {
        return Ok(());
    }
    match kind {
        "message.im" => messages::unheard(bot, event).await,
        _ => Ok(()),
    }
}
/// The kind of `event`, as the app is told of it: its type, but for a message, which Slack
/// names by the conversation it's in, as `message.im` for one written to the app directly.
fn kind(event: &Value) -> &str {
    let kind = event["type"].as_str().unwrap_or("");
    match (kind, event["channel_type"].as_str()) {
        ("message", Some("channel")) => "message.channels",
        ("message", Some("group")) => "message.groups",
        ("message", Some("im")) => "message.im",
        ("message", Some("mpim")) => "message.mpim",
        _ => kind,
    }
}
/// What each interaction does, by its type and the button, form or shortcut it names, for a
/// workspace Dispatch acts in, with all Slack sent of it in `payload`. The app has none yet:
/// each will be handled from a `match (kind, action)` here, as events are in `on_event`, with
/// a line such as `("block_actions", feature::ACTION) => feature::clicked(bot, payload).await`.
async fn on_interaction(_bot: &Bot, _kind: &str, _action: &str, _payload: &Value) -> Result<()> {
    Ok(())
}

/// Slack's events, at `/slack/events`.
pub async fn events(state: Arc<State>, request: Request) -> Response {
    let sent = match received(&state, request, EVENTS_PATH).await {
        Ok(body) => serde_json::from_slice::<Value>(&body),
        Err(refused) => return middleware::failure(refused),
    };
    let Ok(sent) = sent else {
        return middleware::failure(Error::new("invalid_input", 400));
    };
    match sent["type"].as_str() {
        // Slack checks the address answers it before it sends events there.
        Some("url_verification") => match sent["challenge"].as_str() {
            Some(challenge) if challenge.len() <= 200 => {
                Reply::json(json!({"challenge": challenge})).into_response()
            }
            _ => middleware::failure(Error::new("invalid_input", 400)),
        },
        Some("event_callback") => {
            let id = sent["event_id"].as_str().unwrap_or("").to_owned();
            if !first_time(&id) {
                return StatusCode::OK.into_response();
            }
            let team = sent["team_id"].as_str().unwrap_or("").to_owned();
            let event = sent["event"].clone();
            // The app removed from a workspace, or its tokens revoked there, is kept before
            // Slack has its answer, so a failure has Slack send it again. Anything else is done
            // after: Slack doesn't wait for it.
            if let Some(lifecycle) = Lifecycle::of(&event) {
                return match lifecycle.keep(&state, team).await {
                    Ok(()) => StatusCode::OK.into_response(),
                    Err(error) => {
                        forget(&id);
                        middleware::failure(error)
                    }
                };
            }
            after(state, "slack_event_failed", team, move |bot, again| {
                let event = event.clone();
                async move { on_event(&bot, &event, again).await }
            });
            StatusCode::OK.into_response()
        }
        _ => StatusCode::OK.into_response(),
    }
}

/// What Slack says of the app in a workspace that counts whether or not Dispatch acts there
/// now: it was removed from the workspace, or its tokens there were revoked.
enum Lifecycle {
    Removed,
    Revoked,
}
impl Lifecycle {
    fn of(event: &Value) -> Option<Self> {
        match event["type"].as_str()? {
            "app_uninstalled" => Some(Self::Removed),
            "tokens_revoked"
                if event["tokens"]["bot"]
                    .as_array()
                    .is_some_and(|bots| !bots.is_empty()) =>
            {
                Some(Self::Revoked)
            }
            _ => None,
        }
    }
    /// Keeps it for the DSP the workspace `team` belongs to: forgets the workspace, or breaks
    /// it until someone reconnects it.
    async fn keep(self, state: &Arc<State>, team: String) -> Result<()> {
        let of = team.clone();
        let Some(dsp) = state.read(move |db| db.slack_team_dsp(&of)).await? else {
            return Ok(());
        };
        state
            .write(Changes::Everything, move |db| match self {
                Self::Removed => connection::removed(db, &dsp, &team),
                Self::Revoked => connection::broken(db, &dsp, &team),
            })
            .await
    }
}

/// What people do with the app's buttons, forms and shortcuts, at `/slack/interactions`.
/// Slack sends it as a form whose `payload` is its JSON.
pub async fn interactions(state: Arc<State>, request: Request) -> Response {
    let payload = match received(&state, request, INTERACTIONS_PATH).await {
        Ok(body) => url::form_urlencoded::parse(&body)
            .find(|(key, _)| key == "payload")
            .and_then(|(_, payload)| serde_json::from_str::<Value>(&payload).ok()),
        Err(refused) => return middleware::failure(refused),
    };
    let Some(payload) = payload else {
        return middleware::failure(Error::new("invalid_input", 400));
    };
    let team = payload["team"]["id"].as_str().unwrap_or("").to_owned();
    after(state, "slack_interaction_failed", team, move |bot, _| {
        let payload = payload.clone();
        async move {
            let kind = payload["type"].as_str().unwrap_or("");
            // A button's, or else a form's or a shortcut's.
            let action = payload["actions"][0]["action_id"]
                .as_str()
                .or_else(|| payload["view"]["callback_id"].as_str())
                .or_else(|| payload["callback_id"].as_str())
                .unwrap_or("");
            on_interaction(&bot, kind, action, &payload).await
        }
    });
    StatusCode::OK.into_response()
}

/// Does `work` with the bot in the workspace `team` once Slack has its answer, while Dispatch
/// acts there, tried again soon when it fails, told whether it's again: why its last try failed
/// is logged as `failed`, with the workspace's DSP.
fn after<F>(
    state: Arc<State>,
    failed: &'static str,
    team: String,
    work: impl Fn(Bot, bool) -> F + Send + Sync + 'static,
) where
    F: Future<Output = Result<()>> + Send + 'static,
{
    tokio::spawn(async move {
        let (serving, of, work) = (&state, &team, &work);
        let tried = work::retried(|again| async move {
            match Bot::serving(serving, of).await? {
                Some(bot) => work(bot, again).await,
                None => Ok(()),
            }
        })
        .await;
        if let Err(error) = tried {
            let dsp = state.read(move |db| db.slack_team_dsp(&team)).await;
            let dsp = dsp.ok().flatten();
            observability::event("warn", failed, json!({"dspId": dsp, "error": error.code}));
        }
    });
}

/// Whether `body` came from Slack: signed with `secret`, as Slack signs
/// `v0:<timestamp>:<body>`, at a time within five minutes of `now`, in seconds, so a request
/// sent again later is refused.
pub fn signed(secret: &str, headers: &HeaderMap, body: &[u8], now: i64) -> bool {
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .unwrap_or("")
    };
    let timestamp = header("x-slack-request-timestamp");
    let Some(sent) = header("x-slack-signature").strip_prefix("v0=") else {
        return false;
    };
    if timestamp
        .parse::<i64>()
        .map_or(true, |at| (now - at).abs() > 5 * 60)
    {
        return false;
    }
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(secret.as_bytes())
        .expect("HMAC supports any key length");
    mac.update(format!("v0:{timestamp}:").as_bytes());
    mac.update(body);
    crypto::equal(&crypto::hex(&mac.finalize().into_bytes()), sent)
}
/// The body of a request Slack sent to `pattern`, once its signature is checked. It may be up
/// to 64 KiB, as any request's may: a form with many fields, as a `view_submission` brings,
/// needs more.
async fn received(
    state: &State,
    request: Request,
    pattern: &'static str,
) -> std::result::Result<Bytes, Error> {
    let (parts, body) = request.into_parts();
    middleware::address(state, &parts, pattern)?;
    let slack = Slack::of(&state.config)?;
    let body = middleware::bytes(body).await?;
    if !signed(slack.signing_secret(), &parts.headers, &body, now() / 1000) {
        return Err(Error::new("slack_unsigned", 401));
    }
    Ok(body)
}

/// Whether this is the first time Slack sent the event `id`: it sends one again when an answer
/// was slow or lost. Each is remembered for a quarter of an hour.
fn first_time(id: &str) -> bool {
    const KEPT_MS: i64 = 15 * 60 * 1000;
    const MOST: usize = 2000;
    if id.is_empty() {
        return true;
    }
    let at = now();
    let mut seen = seen();
    while seen
        .front()
        .is_some_and(|(_, when)| at - when > KEPT_MS || seen.len() >= MOST)
    {
        seen.pop_front();
    }
    if seen.iter().any(|(sent, _)| sent == id) {
        return false;
    }
    seen.push_back((id.to_owned(), at));
    true
}
/// The events Slack sent lately, by ID, with when each came.
fn seen() -> MutexGuard<'static, VecDeque<(String, i64)>> {
    static SEEN: LazyLock<Mutex<VecDeque<(String, i64)>>> = LazyLock::new(Default::default);
    SEEN.lock().unwrap_or_else(|poison| poison.into_inner())
}
/// Forgets the event `id`, which failed, so Slack sending it again is handled.
fn forget(id: &str) {
    seen().retain(|(sent, _)| sent != id);
}

#[cfg(test)]
#[path = "../tests/backend/inbound.rs"]
mod tests;
