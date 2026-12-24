//! The app's bot in one of a DSP's workspaces: what everything that acts in Slack holds, and
//! its only way to call Slack. It calls any of Slack's API methods there with the workspace's
//! token. Slack's tokens last twelve hours: the bot renews one before using it once less than
//! an hour and five minutes is left, so the hourly check renews a token before it ends, with a
//! refresh token Slack honours once, and keeps the new pair at once. One renewal runs at a time
//! for each workspace, so two never spend the same refresh token.
pub(crate) mod pacing;

use super::{
    connection, kit,
    slack::{Bytestream, Called, Slack, Tokens},
    storage::workspaces::WorkspaceStore,
};
use dispatch_core::{
    Changes, Error, Result, State,
    db::{Store, now},
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};

/// How near its end a token is renewed before it's used: within the hourly check's hour, and
/// five minutes more, so the check renews one before it ends.
const RENEW_WITHIN_MS: i64 = 65 * 60 * 1000;
/// How long Slack asking the bot to slow down is waited out, at most: half a minute, as someone
/// may be waiting on the answer; and for work in the background, two minutes.
const WAITED: Duration = Duration::from_secs(30);
const WAITED_PATIENTLY: Duration = Duration::from_secs(2 * 60);

type Check = Arc<dyn Fn(&Store) -> Result<()> + Send + Sync>;

/// The bot in the DSP's workspace `team`.
pub struct Bot {
    pub state: Arc<State>,
    pub dsp: String,
    pub team: String,
    /// How long Slack asking it to slow down is waited out, at most.
    waits: Duration,
    /// When no call may start any more, in milliseconds, if ever.
    until: Option<i64>,
    check: Option<Check>,
}
impl Bot {
    pub fn new(state: &Arc<State>, dsp: &str, team: &str) -> Self {
        Self {
            state: state.clone(),
            dsp: dsp.to_owned(),
            team: team.to_owned(),
            waits: WAITED,
            until: None,
            check: None,
        }
    }
    /// The bot for work in the background, nobody waiting on its answers: Slack asking it to slow
    /// down is waited out for up to two minutes, except that throttled DM opens return to the queue.
    pub fn patient(self) -> Self {
        Self {
            waits: WAITED_PATIENTLY,
            ..self
        }
    }
    /// The bot for work that mustn't reach Slack from `deadline`, in milliseconds: no call to
    /// Slack starts from then, its token renewed or not, failing `slack_past_deadline`; and Slack
    /// asking this call to slow down fails it at once, leaving retries to the queue.
    pub fn until(self, deadline: i64) -> Self {
        Self {
            waits: Duration::ZERO,
            until: Some(deadline),
            ..self
        }
    }
    /// Revalidate the intended recipient after pacing, even on a repeated post.
    pub fn before_call(
        mut self,
        check: impl Fn(&Store) -> Result<()> + Send + Sync + 'static,
    ) -> Self {
        self.check = Some(Arc::new(check));
        self
    }
    /// When Slack will next accept this method, in epoch milliseconds.
    pub fn cooldown_until(dsp: &str, team: &str, method: &str) -> Option<i64> {
        pacing::cooldown(dsp, team, method)
    }
    /// Whether a call may still start, by the bot's deadline.
    fn in_time(&self) -> Result<()> {
        match self.until {
            Some(until) if now() >= until => Err(Error::new(kit::PAST_DEADLINE.as_str(), 409)),
            _ => Ok(()),
        }
    }
    /// The bot in the workspace `team`, for the DSP it belongs to, while Dispatch acts there:
    /// the DSP active, Slack on for it, and the workspace connected and working.
    pub async fn serving(state: &Arc<State>, team: &str) -> Result<Option<Self>> {
        let of = team.to_owned();
        let dsp = state
            .read(move |db| {
                let Some(dsp) = db.slack_team_dsp(&of)? else {
                    return Ok(None);
                };
                let working = db
                    .slack_workspace(&dsp, &of)?
                    .is_some_and(|workspace| !workspace.broken);
                Ok((working && connection::open(db, &dsp)?).then_some(dsp))
            })
            .await?;
        Ok(dsp.map(|dsp| Self::new(state, &dsp, team)))
    }

    /// Calls Slack's API method `method` with `args`: Slack's answer. A token Slack says
    /// expired is renewed and the call made again, once. Slack asking it to slow down is waited
    /// out, twice at most, up to half a minute, or two for a `patient` bot. A bot with a
    /// deadline respects a prior cooldown but returns a new 429 to the queue. Each try is refused once the DSP is disabled,
    /// though an earlier one was made. Slack no longer honouring the workspace's tokens breaks
    /// it, until someone reconnects it.
    pub async fn call(&self, method: &str, args: &Value) -> Result<Value> {
        let slack = Slack::of(&self.state.config)?;
        let gate = pacing::gate(&self.dsp, &self.team, method);
        let background =
            self.waits != WAITED && matches!(method, "chat.postMessage" | "conversations.open");
        // Waiting on an open would stall posts to existing DMs in the same workspace.
        let defer_open = background && method == "conversations.open";
        let channel = if method == "chat.postMessage" {
            args["channel"].as_str()
        } else {
            None
        };
        let (mut renewed, mut slowed) = (false, 0);
        let answer = loop {
            self.in_time()?;
            // An earlier call may already have put this method on cooldown. A deadline
            // limits admission too. Never hold a durable claim indefinitely behind replies.
            let budget = match self.until {
                Some(until) => Duration::from_millis(until.saturating_sub(now()).max(0) as u64)
                    .min(WAITED_PATIENTLY),
                None => self.waits,
            };
            let mut turn = gate.turn(channel, background, budget, defer_open).await?;
            let token = self.acting().await?;
            if let Some(check) = self.check.clone() {
                self.state.read(move |db| check(db)).await?;
            }
            self.in_time()?;
            turn.started(channel, background);
            let answer = slack.call(&token, method, args).await;
            if let Ok(Called::SlowDown(wait)) = &answer {
                gate.slow(*wait);
            }
            drop(turn);
            match answer {
                Ok(Called::Answered(answer)) => break Ok(answer),
                Ok(Called::SlowDown(wait)) if !defer_open && slowed < 2 && wait <= self.waits => {
                    slowed += 1;
                }
                Ok(Called::SlowDown(_)) => break Err(Error::new(kit::RATE_LIMITED.as_str(), 503)),
                Err(error) if error.code == "slack_token_expired" && !renewed => {
                    renewed = true;
                    self.instead_of(&token).await?;
                }
                Err(error) => break Err(error),
            }
        };
        if let Err(error) = &answer
            && error.code == "slack_connection_broken"
        {
            self.broken().await?;
        }
        answer
    }

    /// Downloads the file of type `mime` Slack keeps at `url`, its `url_private_download`: its
    /// bytes as they arrive. One the bot may not read yet is refused as a permission the
    /// workspace hasn't approved (`slack_needs_update`).
    pub async fn download(&self, url: &str, mime: &str) -> Result<Bytestream> {
        let token = self.acting().await?;
        Slack::of(&self.state.config)?
            .download(&token, url, mime)
            .await
    }
    /// Downloads the picture Slack keeps at `url`, one of its own addresses that needs no token,
    /// as a workspace's logo's is: its bytes, at most `most` of them.
    pub async fn picture(&self, url: &url::Url, most: usize) -> Result<Vec<u8>> {
        self.active().await?;
        Slack::of(&self.state.config)?.picture(url, most).await
    }
    /// Uploads a file named `name` of `length` bytes as the bot (`files:write`), shared in no
    /// conversation, for a message's blocks to show: its ID in Slack.
    pub async fn upload(&self, name: &str, length: u64, bytes: Bytestream) -> Result<String> {
        let reserved = self
            .call(
                "files.getUploadURLExternal",
                &json!({"filename": name, "length": length}),
            )
            .await?;
        let (Some(url), Some(id)) = (
            reserved["upload_url"].as_str(),
            reserved["file_id"].as_str(),
        ) else {
            return Err(Error::new("slack_refused", 502));
        };
        self.active().await?;
        Slack::of(&self.state.config)?
            .upload(url, length, bytes)
            .await?;
        let finished = json!({"files": [{"id": id, "title": name}]});
        self.call("files.completeUploadExternal", &finished).await?;
        Ok(id.to_owned())
    }

    /// Whether the bot still acts for the DSP: refused once it's disabled (`dsp_unavailable`),
    /// though the bot was made before, as nothing acts for a disabled DSP.
    async fn active(&self) -> Result<()> {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| db.ensure_dsp_active(&dsp).map(drop))
            .await
    }
    /// Keeps what the bot learned from Slack in the DSP's data, in one database turn that checks
    /// the DSP is still active: refused once it's disabled (`dsp_unavailable`), though Slack
    /// answered before.
    pub async fn keep<T: Send + 'static>(
        &self,
        f: impl FnOnce(&Store) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let dsp = self.dsp.clone();
        self.state
            .write(Changes::Everything, move |db| {
                db.ensure_dsp_active(&dsp)?;
                f(db)
            })
            .await
    }
    /// The workspace's access token for acting there, as `token`, while the DSP is active.
    async fn acting(&self) -> Result<String> {
        self.renewed(Self::ending, true).await
    }
    /// The workspace's access token, renewed first when it nears its end, whether the DSP is
    /// disabled or not, as taking the app out of the workspace needs it.
    pub async fn token(&self) -> Result<String> {
        self.renewed(Self::ending, false).await
    }
    /// Whether the kept token nears its end.
    fn ending(kept: &Tokens) -> bool {
        kept.expires_at
            .is_some_and(|expires| expires - now() <= RENEW_WITHIN_MS)
    }
    /// A token for acting in place of `refused`, which Slack said expired: renewed, unless
    /// another call renewed it meanwhile.
    async fn instead_of(&self, refused: &str) -> Result<String> {
        self.renewed(|kept| kept.access == refused, true).await
    }
    /// The workspace's access token, renewed first when `due` says so of the kept tokens; when
    /// `acting`, only while the DSP is active, checked just before Slack is asked to renew it
    /// and again just before it's answered. Slack refusing to renew it breaks the workspace.
    async fn renewed(&self, due: impl FnOnce(&Tokens) -> bool, acting: bool) -> Result<String> {
        let lock = lock("renewing", &self.dsp, &self.team);
        let _renewing = lock.lock().await;
        let (dsp, team) = (self.dsp.clone(), self.team.clone());
        let kept = self
            .state
            .read(move |db| {
                if acting {
                    db.ensure_dsp_active(&dsp)?;
                }
                db.slack_tokens(&dsp, &team)
            })
            .await?
            .ok_or_else(|| Error::new("slack_not_connected", 404))?;
        // A token without a refresh token never expires: the app's rotation is off.
        let Some(refresh) = kept.refresh.clone().filter(|_| due(&kept)) else {
            return Ok(kept.access);
        };
        match Slack::of(&self.state.config)?.refresh(&refresh).await {
            Ok(tokens) => {
                let access = tokens.access.clone();
                let (dsp, team) = (self.dsp.clone(), self.team.clone());
                self.state
                    .write(Changes::Everything, move |db| {
                        db.save_slack_tokens(&dsp, &team, &tokens)
                    })
                    .await?;
                if acting {
                    self.active().await?;
                }
                Ok(access)
            }
            Err(error) => {
                if error.code == "slack_connection_broken" {
                    self.broken().await?;
                }
                Err(error)
            }
        }
    }

    async fn broken(&self) -> Result<()> {
        let (dsp, team) = (self.dsp.clone(), self.team.clone());
        self.state
            .write(Changes::Everything, move |db| {
                connection::broken(db, &dsp, &team)
            })
            .await
    }
}

/// The lock on one kind of work in each workspace, as renewing its tokens or keeping its
/// members, so two of it never overlap there.
pub(super) fn lock(work: &str, dsp: &str, team: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> =
        LazyLock::new(Default::default);
    LOCKS
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .entry(format!("{work}:{dsp}:{team}"))
        .or_default()
        .clone()
}

#[cfg(test)]
#[path = "../tests/backend/bot.rs"]
mod tests;
