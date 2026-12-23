//! Calling the hub: a signed request, its answer, and what the log says of one that failed.
use super::{Hub, today};
use dispatch_core::{
    Error, Result,
    db::now,
    foundation::{crypto, observability},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
    time::{Duration, Instant},
};

/// What the hub is told or asked, each an address of its own there.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Call {
    /// How one DSP is.
    Sync,
    /// Every DSP's short code.
    Codes,
    /// How a member's day goes.
    Progress,
}
impl Call {
    fn name(self) -> &'static str {
        match self {
            Self::Sync => "sync",
            Self::Codes => "codes",
            Self::Progress => "progress",
        }
    }
}

/// The hub not answering, or not in time.
pub(super) const UNREACHABLE: &str = "games_hub_unreachable";
/// The hub answering with something else than it was asked for.
const REFUSED: &str = "games_hub_refused";

/// The most an answer may be: six games' covers, many times over.
const MOST: usize = 512 * 1024;
/// How often a call that keeps failing is logged again.
const AGAIN: Duration = Duration::from_secs(10 * 60);

static HTTP: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("the TLS backend is built in")
});
/// When each call's failing was last logged.
static LOGGED: LazyLock<Mutex<HashMap<Call, Instant>>> = LazyLock::new(Mutex::default);

impl Hub {
    /// Says `body` to the hub, waiting `most` for its answer: none where it answers that there is
    /// no such DSP. A failure is logged with the DSP it was about, never with what was said.
    pub(super) async fn call(
        &self,
        call: Call,
        dsp: Option<&str>,
        body: String,
        most: Duration,
    ) -> Result<Option<Value>> {
        if !self.live {
            return Ok(Some(match call {
                Call::Sync => json!({"state": "linked"}),
                Call::Codes => json!({}),
                Call::Progress => today::made_up(),
            }));
        }
        let (status, answer) = match self.send(call, body, most).await {
            Ok((200, Some(answer))) => return Ok(Some(answer)),
            Ok((404, _)) if call == Call::Progress => return Ok(None),
            Ok((status, _)) => (Some(status), REFUSED),
            Err(_) => (None, UNREACHABLE),
        };
        if due(call, Instant::now()) {
            observability::event(
                "error",
                "games_hub_failed",
                json!({"call": call.name(), "dspId": dsp, "status": status, "error": answer}),
            );
        }
        Err(Error::new(answer, 503))
    }
    /// The answer's status, and what it says where that is JSON of a sensible size.
    async fn send(
        &self,
        call: Call,
        body: String,
        most: Duration,
    ) -> reqwest::Result<(u16, Option<Value>)> {
        let at = now();
        let signature = crypto::sign(self.secret.as_bytes(), &format!("sync.{at}.{body}"));
        let mut response = HTTP
            .post(format!("{}/api/dispatch/{}", self.origin, call.name()))
            .timeout(most)
            .header("content-type", "application/json")
            .header("x-dispatch-at", at)
            .header("x-dispatch-signature", signature)
            .body(body)
            .send()
            .await?;
        let mut answer = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            answer.extend_from_slice(&chunk);
            if answer.len() > MOST {
                return Ok((response.status().as_u16(), None));
            }
        }
        Ok((
            response.status().as_u16(),
            serde_json::from_slice(&answer).ok(),
        ))
    }
}

/// Whether a failure of `call` is logged at `at`: a hub that stays down doesn't fill the log.
pub(super) fn due(call: Call, at: Instant) -> bool {
    let mut logged = LOGGED.lock().unwrap_or_else(|poison| poison.into_inner());
    let due = logged
        .get(&call)
        .is_none_or(|last| at.saturating_duration_since(*last) >= AGAIN);
    if due {
        logged.insert(call, at);
    }
    due
}
