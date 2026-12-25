//! One account's turn at Cortex, shared by everything on this server that asks it for an
//! account's data: a day's routes and meals, the performance datasets, DVIC's weeks and the
//! roster's photos. Amazon limits each account, not each reader, so a live read and a job
//! that start together must not each ask for a burst of their own.
//!
//! A gate admits a few requests at once, in the order they came, so a reader with many to ask
//! for leaves room for one with few. A request Cortex throttles (HTTP 429) starts a
//! cooldown for every reader of the account and narrows what is admitted next, down to one
//! at a time; reads that then meet no throttle widen it again, a step at a time. Each step also
//! spaces the account's live reads further apart (`Gate::pace`). The gates live as long as the
//! server, one for each company at each Cortex origin.
use super::{CAPTCHA, application, captcha};
use crate as cortex;
use dispatch_core::{
    Code, Error, Result,
    collection::{
        browser::{
            Pending, Run,
            http::{Refusal, WireError},
        },
        readers,
    },
    ensure,
    foundation::{config::Config, observability},
};
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, watch},
    time::{Instant, sleep_until},
};

/// Requests admitted at once: four, the widest Cortex was seen to answer without throttling
/// since it began to, then fewer after each cooldown.
const WIDTHS: [usize; 3] = [4, 2, 1];
/// How far apart live reads are at least, at each of `WIDTHS`: as often as their DSP chose at the
/// widest.
const PACES: [Duration; WIDTHS.len()] = [
    Duration::ZERO,
    Duration::from_secs(60),
    Duration::from_secs(120),
];
/// How long a throttle that names no delay leaves the account alone.
pub(crate) const PAUSE: Duration = Duration::from_secs(10);
/// Reads in a row that meet no throttle before a narrowed gate widens a step.
const CLEAN_READS: usize = 3;
/// Times a turn's request is asked for at most, so one Cortex throttles with no delay ends.
const ROUNDS: usize = 12;
/// What a read spends waiting on throttling at most: a longer cooldown fails it promptly and stays
/// with the gate for a later attempt.
const BUDGET: Duration = Duration::from_secs(120);
/// A throttle's delay, bounded before it is added to an instant.
const MAX_COOLDOWN: Duration = Duration::from_secs(24 * 60 * 60);

/// Each gate by its account: the origin, then the company there.
type Gates = HashMap<(String, String), Arc<Gate>>;
static GATES: LazyLock<Mutex<Gates>> = LazyLock::new(Mutex::default);

/// The gate of `provider`, a company on Cortex, at `origin`.
pub(crate) fn of(origin: &str, provider: &str) -> Arc<Gate> {
    GATES
        .lock()
        .expect("cortex gates")
        .entry((origin.to_owned(), provider.to_owned()))
        .or_default()
        .clone()
}
/// How far apart live reads of `provider`, a company on Cortex, are to be for now, in a server with
/// `config` (`Gate::pace`).
pub fn pace(config: &Config, provider: &str) -> Duration {
    let (origin, _) = application(config.fixture_url.as_deref());
    of(&origin, provider).pace()
}

#[derive(Default)]
pub(crate) struct Gate {
    /// Changed a step at a time, each whole: two readers of the account never widen it twice
    /// for one run of clean reads, nor write over each other's throttle.
    state: Mutex<State>,
    /// The requests waiting for a place, first come, first served: the first holds it while it
    /// waits for one to be free.
    line: tokio::sync::Mutex<()>,
    freed: Notify,
}
#[derive(Default)]
struct State {
    /// Until when no request is admitted, after a throttle.
    until: Option<Instant>,
    /// How far down `WIDTHS` the cooldowns waited out have brought the account's reads.
    narrowed: usize,
    /// Reads in a row that met no throttle, while narrowed.
    clean: usize,
    /// Requests admitted and not yet answered.
    admitted: usize,
}

/// A request's place among those admitted, given up as it is dropped.
pub(crate) struct Admitted(Arc<Gate>);
impl Drop for Admitted {
    fn drop(&mut self) {
        self.0.state().admitted -= 1;
        self.0.freed.notify_waiters();
    }
}

impl Gate {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().expect("cortex gate")
    }
    /// Requests admitted at once now.
    pub(crate) fn width(&self) -> usize {
        WIDTHS[self.state().narrowed]
    }
    /// Whether it admits fewer at once than it starts at.
    pub(crate) fn narrowed(&self) -> bool {
        self.state().narrowed > 0
    }
    /// How far apart the account's live reads are to be for now: a cooldown yet to be waited out
    /// spaces them as the narrower gate it leaves will.
    pub(crate) fn pace(&self) -> Duration {
        let state = self.state();
        let narrowed = state.narrowed + usize::from(state.until.is_some());
        PACES[narrowed.min(PACES.len() - 1)]
    }
    /// A place among the requests admitted, once those that came before have theirs and one is
    /// free at the width it has then.
    pub(crate) async fn admit(self: &Arc<Self>) -> Admitted {
        let _first = self.line.lock().await;
        loop {
            let freed = self.freed.notified();
            tokio::pin!(freed);
            // Listening before the count is read, so a place freed meanwhile is not missed.
            freed.as_mut().enable();
            {
                let mut state = self.state();
                if state.admitted < WIDTHS[state.narrowed] {
                    state.admitted += 1;
                    return Admitted(self.clone());
                }
            }
            freed.await;
        }
    }
    /// A place among the requests admitted, when one is free now, none that came before waits
    /// for it, and no throttle's cooldown is under way or yet to be waited out.
    pub(crate) fn admit_now(self: &Arc<Self>) -> Option<Admitted> {
        let _first = self.line.try_lock().ok()?;
        let mut state = self.state();
        (state.until.is_none() && state.admitted < WIDTHS[state.narrowed]).then(|| {
            state.admitted += 1;
            Admitted(self.clone())
        })
    }
    /// Cortex throttled a request: no reader of the account asks again before `retry` has
    /// passed, `MAX_COOLDOWN` at most, nor before a longer cooldown already under way.
    pub(crate) fn throttled(&self, retry: Duration) {
        let until = Instant::now() + retry.min(MAX_COOLDOWN);
        let mut state = self.state();
        state.clean = 0;
        state.until = Some(state.until.map_or(until, |previous| previous.max(until)));
    }
    /// A read ended whole having met no throttle: enough of them in a row widen a narrowed
    /// gate a step, but none while a throttle's cooldown is yet to be waited out.
    pub(crate) fn read_clean(&self) {
        let mut state = self.state();
        if state.narrowed == 0 || state.until.is_some() {
            return;
        }
        state.clean += 1;
        if state.clean >= CLEAN_READS {
            state.clean = 0;
            state.narrowed -= 1;
            drop(state);
            // The places a wider gate has are free at once.
            self.freed.notify_waiters();
        }
    }
    /// Whether a cooldown is under way.
    pub(crate) fn cooling(&self) -> bool {
        self.cooldown().is_some_and(|until| until > Instant::now())
    }
    /// The cooldown a throttle left, under way or passed unobserved since.
    pub(crate) fn cooldown(&self) -> Option<Instant> {
        self.state().until
    }
    /// The cooldown until `waited` was waited out: it is let go, once for every reader that
    /// waited, and the gate admits fewer at once from then on, down to one. One a throttle since
    /// made longer stays, to be waited out too.
    pub(crate) fn cooled(&self, waited: Instant) {
        let mut state = self.state();
        if state.until == Some(waited) {
            state.until = None;
            state.narrowed = (state.narrowed + 1).min(WIDTHS.len() - 1);
        }
    }
}

/// What a read may still spend waiting on throttling, and until when it waits already:
/// requests that wait out one cooldown together, as both of a day's lists may, spend it once.
pub(crate) struct Budget(Mutex<Waits>);
struct Waits {
    remaining: Duration,
    until: Option<Instant>,
}
impl Budget {
    /// All a read may wait: `BUDGET`.
    pub(crate) fn whole() -> Self {
        Self(Mutex::new(Waits {
            remaining: BUDGET,
            until: None,
        }))
    }
    /// Waits out a cooldown at `gate`, under way or passed unobserved, as one may while the
    /// requests in flight drained: whether there was one. A healthy read has no timer or added
    /// wait. One past what is left fails the read (`cortex_throttled`) and stays with the gate.
    /// Whether the read may still ask is its caller's.
    pub(crate) async fn wait(&self, gate: &Gate) -> Result<bool> {
        let Some(until) = gate.cooldown() else {
            return Ok(false);
        };
        let now = Instant::now();
        {
            let mut waits = self.0.lock().expect("cortex budget");
            // Only what this wait adds to one under way is spent.
            let from = waits.until.map_or(now, |waited| waited.max(now));
            let delay = until.saturating_duration_since(from);
            if delay > waits.remaining {
                return Err(throttled());
            }
            waits.remaining -= delay;
            waits.until = Some(from.max(until));
        }
        // A live read has nothing to do until then: another DSP's reads in its turn. One whose
        // cooldown passed while it drained goes on in the turn it has.
        if until > now {
            readers::aside(sleep_until(until)).await;
        }
        gate.cooled(until);
        Ok(true)
    }
}

/// Whether what a read is for may still ask Cortex with its session, asked again after a wait
/// and just before each request is sent, once it waited its place. It owns what it asks with,
/// so no check borrows a stale database snapshot.
pub type Authority = dyn Fn() -> Pending<'static, ()> + Send + Sync;
/// The authority of the job `run` is an attempt of: still this worker's, not cancelled, and
/// its DSP, feature, member and connection all as they were.
pub(crate) fn job(run: &Run<'_>) -> Box<Authority> {
    let (state, job, owner) = (run.state.clone(), run.job.to_owned(), run.owner.to_owned());
    Box::new(move || {
        let (state, job, owner) = (state.clone(), job.clone(), owner.clone());
        Box::pin(async move {
            state
                .read(move |db| db.guard(&job, &owner).map(|_| ()))
                .await
        })
    })
}
/// One read's requests at the account's gate, each asked on its own rather than in rounds,
/// as the performance datasets, DVIC's weeks and the roster's photos are. A request waits out
/// a cooldown under way, then its place; one Cortex throttles is asked again once the
/// account has cooled, fewer at once, while the read's budget for waiting and `ROUNDS` last.
/// A healthy read has no timer or added wait.
pub(crate) struct Turn {
    gate: Arc<Gate>,
    authority: Box<Authority>,
    budget: Budget,
    /// Whether it asked anything, and whether Cortex throttled any of it.
    asked: AtomicBool,
    throttled: AtomicBool,
    /// Whether what it reads for failed already, so that a request waiting its place is not
    /// sent.
    stopped: watch::Sender<bool>,
}
impl Turn {
    /// A read at the gate of `provider`, a company on Cortex, at `origin`, for as long as
    /// `authority` allows.
    pub(crate) fn of(origin: &str, provider: &str, authority: Box<Authority>) -> Self {
        Self {
            gate: of(origin, provider),
            authority,
            budget: Budget::whole(),
            asked: AtomicBool::new(false),
            throttled: AtomicBool::new(false),
            stopped: watch::Sender::new(false),
        }
    }
    /// What it reads for has failed: nothing it has not yet sent is sent.
    pub(crate) fn stop(&self) {
        self.stopped.send_replace(true);
    }
    /// What `send` answered once admitted: asked again after each throttle while the turn
    /// lasts. `endpoint`, fixed and without identifiers, is what a throttle is logged as.
    /// A throttle that outlasts the turn fails it (`cortex_throttled`), keeping its cooldown
    /// with the gate. One Cortex answers only a person stops the turn (`captcha`).
    pub(crate) async fn ask<T, Fut>(
        &self,
        endpoint: &'static str,
        send: impl Fn() -> Fut,
    ) -> Result<std::result::Result<T, WireError>>
    where
        Fut: Future<Output = std::result::Result<T, WireError>>,
    {
        self.asked.store(true, Ordering::Relaxed);
        for _ in 0..ROUNDS {
            // Whatever it waits on before it is sent, a cooldown, its place or its authority,
            // it stops waiting once the turn has stopped.
            let admitted = tokio::select! {
                biased;
                _ = self.halted() => return Err(Error::new(STOPPED, 409)),
                admitted = self.admitted() => admitted?,
            };
            ensure(!*self.stopped.borrow(), STOPPED, 409)?;
            let answer = send().await;
            match answer {
                // The cooldown is the gate's before the place is free, so no request
                // admitted in its place goes out unaware of it.
                Err(error) if error.status == Some(429) => {
                    self.throttled(endpoint, &error);
                    drop(admitted);
                }
                Err(error) if matches!(error.refusal, Refusal::Unreadable(CAPTCHA)) => {
                    self.stop();
                    return Err(captcha());
                }
                answer => return Ok(answer),
            }
        }
        Err(throttled())
    }
    /// Once the turn has stopped.
    async fn halted(&self) {
        let _ = self.stopped.subscribe().wait_for(|stopped| *stopped).await;
    }
    /// The read ended whole: one that met no throttle counts toward widening a narrowed gate.
    pub(crate) fn finished(&self) {
        if self.asked.load(Ordering::Relaxed) && !self.throttled.load(Ordering::Relaxed) {
            self.gate.read_clean();
        }
    }
    /// A place among the account's requests, once no cooldown is under way and the reader may
    /// still ask.
    async fn admitted(&self) -> Result<Admitted> {
        loop {
            self.budget.wait(&self.gate).await?;
            let admitted = self.gate.admit().await;
            // A request that waited may no longer be the reader's to send.
            (self.authority)().await?;
            // A throttle met while it waited, for its place or that answer, is waited out first.
            if self.gate.cooldown().is_none() {
                return Ok(admitted);
            }
        }
    }
    fn throttled(&self, endpoint: &'static str, error: &WireError) {
        self.throttled.store(true, Ordering::Relaxed);
        self.gate.throttled(error.retry_after.unwrap_or(PAUSE));
        observability::event(
            "warn",
            "cortex.read_throttled",
            json!({"endpoint":endpoint,"downloads":self.gate.width(),
                "retryAfterMs":error.retry_after.map(|d|d.as_millis().min(u64::MAX as u128) as u64)}),
        );
    }
}
/// What a request a stopped turn did not send fails with: never a read's own error, which
/// the request that failed it gives.
const STOPPED: &str = "cortex_read_stopped";
/// What `reads`, made at once and each let finish, came to, in order, or why they failed: as
/// Cortex asks for a person, which no other failure may hide, else as the first that failed,
/// before any request a stopped turn did not send.
pub(crate) fn drained<T>(mut reads: Vec<Result<T>>) -> Result<Vec<T>> {
    reads.sort_by_key(|read| match read {
        Err(error) if error.is(Code::CaptchaRequired) => 0,
        Err(error) if error.code != STOPPED => 1,
        _ => 2,
    });
    reads.into_iter().collect()
}
/// What a throttle that outlasts a read fails it with.
pub(crate) fn throttled() -> Error {
    Error::new(cortex::codes::CORTEX_THROTTLED.as_str(), 502)
}

#[cfg(test)]
#[path = "../tests/backend/gate.rs"]
pub(crate) mod tests;
