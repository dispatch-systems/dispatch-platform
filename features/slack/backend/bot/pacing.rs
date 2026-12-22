//! One gate per Slack method in a workspace, shared by every bot in this process.
//! Waiters never reserve future slots. Only a request about to leave starts the next interval.
use super::*;
use tokio::{
    sync::{Mutex as AsyncMutex, MutexGuard, RwLock},
    time::{Instant, sleep, timeout},
};

const BACKGROUND: Duration = Duration::from_secs(2);
const CHANNEL: Duration = Duration::from_secs(1);

type Key = (String, String, String);
static GATES: LazyLock<Mutex<HashMap<Key, Arc<Gate>>>> = LazyLock::new(Default::default);

pub(super) fn gate(dsp: &str, team: &str, method: &str) -> Arc<Gate> {
    GATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry((dsp.into(), team.into(), method.into()))
        .or_default()
        .clone()
}

pub(crate) fn forgotten(dsp: &str) {
    GATES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(of, _, _), _| of != dsp);
}

pub(super) fn cooldown(dsp: &str, team: &str, method: &str) -> Option<i64> {
    let gates = GATES.lock().unwrap_or_else(|e| e.into_inner());
    gates
        .get(&(dsp.into(), team.into(), method.into()))
        .map(|gate| gate.remaining())
        .filter(|wait| !wait.is_zero())
        .map(|wait| now().saturating_add(i64::try_from(wait.as_millis()).unwrap_or(i64::MAX)))
}

#[derive(Default)]
pub(super) struct Gate {
    // A queued dispatcher takes precedence over the next background attempt. Cancellation
    // releases its reader automatically, including while waiting for a cooldown.
    priority: RwLock<()>,
    calls: AsyncMutex<Calls>,
    slowed: Mutex<Option<(Instant, Duration)>>,
}

#[derive(Default)]
pub(super) struct Calls {
    background: Option<Instant>,
    channels: HashMap<String, Instant>,
}

impl Gate {
    pub(super) fn slow(&self, wait: Duration) {
        *self.slowed.lock().unwrap_or_else(|e| e.into_inner()) = Some((Instant::now(), wait));
    }

    fn remaining(&self) -> Duration {
        self.slowed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .map_or(Duration::ZERO, |(at, wait)| {
                wait.saturating_sub(at.elapsed())
            })
    }

    /// Hold the method through its answer so a 429 reaches everyone before another
    /// request starts. Release it during every delay, including channel-specific waits.
    pub(super) async fn turn(
        &self,
        channel: Option<&str>,
        background: bool,
        budget: Duration,
        defer_cooldown: bool,
    ) -> Result<MutexGuard<'_, Calls>> {
        let max_cooldown = if defer_cooldown {
            Duration::ZERO
        } else {
            budget
        };
        timeout(budget, self.ready(channel, background, max_cooldown))
            .await
            .map_err(|_| Error::new(kit::RATE_LIMITED.as_str(), 503))?
    }

    async fn ready(
        &self,
        channel: Option<&str>,
        background: bool,
        budget: Duration,
    ) -> Result<MutexGuard<'_, Calls>> {
        let _priority = if background {
            None
        } else {
            Some(self.priority.read().await)
        };
        loop {
            let calls = self.calls.lock().await;
            let cooldown = self.remaining();
            if cooldown > budget {
                return Err(Error::new(kit::RATE_LIMITED.as_str(), 503));
            }
            let wait = cooldown.max(calls.wait(channel, background));
            if !wait.is_zero() {
                drop(calls);
                sleep(wait).await;
            } else if background && self.priority.try_write().is_err() {
                drop(calls);
                drop(self.priority.write().await);
            } else {
                return Ok(calls);
            }
        }
    }
}

impl Calls {
    fn wait(&self, channel: Option<&str>, background: bool) -> Duration {
        let ready = Instant::now();
        let workspace = self.background.filter(|_| background);
        let channel = channel.and_then(|id| self.channels.get(id).copied());
        workspace
            .max(channel)
            .unwrap_or(ready)
            .saturating_duration_since(ready)
    }

    pub(super) fn started(&mut self, channel: Option<&str>, background: bool) {
        let at = Instant::now();
        if background {
            self.background = Some(at + BACKGROUND);
        }
        if let Some(id) = channel {
            self.channels.retain(|_, until| *until > at);
            self.channels.insert(id.to_owned(), at + CHANNEL);
        }
    }
}
