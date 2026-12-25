//! The live readers features declare (`manifest::live_readers`), run within the server rather
//! than as jobs: one light task for each DSP whose reader's feature is on and whose schedule is
//! set, which reads every interval from its window's start on each day the window opens, and
//! holds what its reader keeps in memory between reads. No browser starts unless a hook opens one
//! (`Reading::browser`), and at most `READS_AT_ONCE` reads, and days' stops, run at once across
//! the server. How a reader reads for a DSP, Settings shows with the section that sets when it
//! reads (`reading`).
//!
//! The server plans every DSP's reading as it starts, each minute, and at once when a write
//! switches a feature, saves settings or leaves a connection to its owner
//! (`State::readers_wake`). A task busy too long without moving on is stopped, letting go of its
//! turn to read, and started again on its own, with its memory made anew, while its DSP still
//! reads.
mod plan;
mod records;
mod status;
mod task;
pub(super) mod turn;

pub use status::reading;
pub(super) use status::{Standing, standing};
pub use turn::{aside, together};

use crate::{
    Result, State,
    collection::{
        browser::{ProviderBrowser, http::SignedIn},
        registry::Provider,
    },
    db,
    foundation::observability,
    manifest::{Feature, Reads, registry},
};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use plan::Plan;
use serde_json::json;
use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock,
        atomic::{AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Semaphore, watch},
    task::{AbortHandle, Id, JoinSet},
};

/// How many reads run at once across the server, every reader's for every DSP, and the stops
/// that end their days: what bounds the memory reading takes, and the provider's load,
/// however many DSPs read or stop together. A read waits its turn for as long as its interval
/// at most, and `LONGEST_WAIT`; a stop waits for as long as it takes. A read that only waits, as
/// on a throttle, lets its turn go meanwhile (`aside`).
pub const READS_AT_ONCE: usize = 8;
/// How long a read waits for its turn at most, and then runs at most, though its interval is
/// longer (`Plan::timeout`).
const LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);
/// How many of its timeouts a DSP's task may be busy without moving on, in a read, a hook or
/// its turn to read, before it's stopped and started again. Each moves on within one timeout
/// when it works, and a read whose browser waited for a place within two.
const STALLED_AFTER: i64 = 3;
/// A task's progress while it waits for a time, as its next slot, or for its turn to stop a
/// day, which is no stall.
const WAITING: i64 = i64::MAX;

/// One DSP's reading, as each hook of its reader is handed it.
pub struct Reading {
    pub state: Arc<State>,
    pub dsp: String,
    /// The day its window opened on, where the DSP is: today, as the server reckons it.
    pub day: Date,
    pub timezone: TimeZone,
    /// The reader, by its id, whose browser closes as it stops for the DSP.
    pub(crate) reader: &'static str,
    /// The feature reading, whose switch the browser it opens answers to.
    pub(crate) feature: &'static Feature,
}
impl Reading {
    /// The DSP's browser for `provider`, signed in as a job's is, through the same limits on
    /// browsers and memory, and the reader's alone until it closes; it closes when dropped, and
    /// as the reader stops for the DSP, as when its feature is switched off.
    /// What a hook takes from it, as its session's cookies (`http::Http::signed_in`), it keeps
    /// in memory only. Refused while the feature is off for the DSP (`feature_disabled`),
    /// while another browser of the DSP's for that provider is open (`connection_busy`), and
    /// when only the owner can finish signing in (`verification_required`).
    pub async fn browser(&self, provider: Provider) -> Result<ProviderBrowser> {
        let (reader, feature) = (self.reader, self.feature.switch.id);
        ProviderBrowser::open(&self.state, &self.dsp, provider, reader, feature).await
    }
    /// The session the DSP's last sign-in to `provider` saved, as a job starts from it with no
    /// browser (`Collector::resumed`), and the revision of the connection it was saved under:
    /// none when none is saved, or while the connection is disabled. It is unchecked: a hook
    /// whose read with it is refused opens the browser.
    pub async fn saved_session(&self, provider: Provider) -> Result<Option<(SignedIn, i64)>> {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| {
                let Some(revision) = db.connection_revision(&dsp, provider)? else {
                    return Ok(None);
                };
                let session = db.saved_session(&dsp, provider, revision)?;
                Ok(session.map(|session| (session, revision)))
            })
            .await
    }
}

/// How far a test has moved the readers' clock on, in milliseconds (`move_clock`): none unless
/// a test server's test moved it. Each task waiting for a time watches it.
static MOVED: LazyLock<watch::Sender<i64>> = LazyLock::new(|| watch::Sender::new(0));

/// The time now, in milliseconds since the epoch, as the readers wait for it: `timed`, and as
/// far as a test moved it on (`move_clock`).
fn now() -> i64 {
    timed() + *MOVED.borrow()
}
/// The system's time, moved on as the runtime's timers are, so a wait for a slot ends when it's
/// due by the same clock. They're one clock unless the runtime's time is paused, as a test's
/// is, which moves only the timers on.
fn timed() -> i64 {
    let timers = tokio::time::Instant::now().into_std();
    let system = std::time::Instant::now();
    let ahead = match timers.checked_duration_since(system) {
        Some(ahead) => ahead.as_millis() as i64,
        None => -(system.duration_since(timers).as_millis() as i64),
    };
    db::now() + ahead
}

/// Moves the readers' clock on to `at`, in milliseconds since the epoch, never back: each task
/// waiting for a time steps again at once, so one whose slot `at` reaches reads. Only a test
/// server lets its test move it (`Config::movable_clock`), to read at each slot rather than
/// wait for it.
pub fn move_clock(at: i64) {
    let ahead = at - timed();
    MOVED.send_if_modified(|moved| {
        let later = ahead > *moved;
        if later {
            *moved = ahead;
        }
        later
    });
}

/// A DSP's reading under way.
struct Running {
    plans: watch::Sender<Option<Plan>>,
    /// Milliseconds its reads may wait and run, by its latest plan: what its stalls are counted
    /// in.
    timeout: i64,
    /// Since when its task has been busy, or `WAITING`.
    progress: Arc<AtomicI64>,
    task: AbortHandle,
}
/// A reader, by its place in the registry, and a DSP.
type Key = (usize, String);

/// Runs every feature's live readers until `stop`, as the server does beside its jobs. Its
/// work waits its turn at the database, as a job's does (`State::patiently`).
pub async fn start(state: Arc<State>, stop: watch::Receiver<bool>) -> Result<()> {
    State::patiently(supervise(state, stop)).await
}

/// Plans each DSP's reading, starts and stops its tasks, and starts again those that stalled.
async fn supervise(state: Arc<State>, mut stop: watch::Receiver<bool>) -> Result<()> {
    let readers: Vec<(&'static Feature, &'static dyn Reads)> = registry().live_readers().collect();
    let reads = Arc::new(Semaphore::new(READS_AT_ONCE));
    let mut tasks = JoinSet::new();
    let mut keys: HashMap<Id, Key> = HashMap::new();
    let mut running: HashMap<Key, Running> = HashMap::new();
    let mut minute = tokio::time::interval(Duration::from_secs(60));
    minute.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = crate::cancelled(&mut stop) => break,
            _ = state.readers_wake.notified() => {}
            _ = minute.tick() => {}
            joined = tasks.join_next_with_id(), if !tasks.is_empty() => {
                let (id, failed) = match joined {
                    Some(Ok((id, ()))) => (id, false),
                    Some(Err(error)) => (error.id(), error.is_panic()),
                    None => continue,
                };
                // One the watchdog started again was forgotten as it was.
                let Some(key) = keys.remove(&id) else { continue };
                running.remove(&key);
                if failed {
                    let reader = readers[key.0].1.id();
                    observability::event(
                        "error",
                        "live.task_failed",
                        json!({"reader":reader,"dspId":key.1}),
                    );
                    continue;
                }
            }
        }
        if readers.is_empty() {
            continue;
        }
        let planned = state
            .read({
                let readers = readers.clone();
                move |db| plans(db, &readers)
            })
            .await;
        let planned = match planned {
            Ok(planned) => planned,
            Err(error) => {
                observability::event("error", "live.unplanned", json!({"error":error.code}));
                continue;
            }
        };
        let served: Vec<&Key> = planned.iter().map(|(key, _)| key).collect();
        for (key, running) in &running {
            // A DSP no longer served stops reading.
            if !served.contains(&key) && running.plans.send_replace(None).is_some() {
                state.close_reader_browsers(&key.1, readers[key.0].1.id());
            }
        }
        for (key, plan) in planned {
            let plan = match plan {
                Ok(plan) => plan,
                Err(error) => {
                    let reader = readers[key.0].1.id();
                    observability::event(
                        "error",
                        "live.unplanned",
                        json!({"reader":reader,"dspId":key.1,"error":error.code}),
                    );
                    continue;
                }
            };
            match running.get_mut(&key) {
                Some(running) => {
                    let stops = plan.is_none() && running.plans.borrow().is_some();
                    if let Some(plan) = &plan {
                        running.timeout = timeout(plan);
                    }
                    running.plans.send_if_modified(|current| {
                        let changed = *current != plan;
                        *current = plan;
                        changed
                    });
                    // What a hook still holds of the DSP's browser fails from now on.
                    if stops {
                        state.close_reader_browsers(&key.1, readers[key.0].1.id());
                    }
                }
                None => {
                    if let Some(plan) = plan {
                        let (feature, reader) = readers[key.0];
                        let task = spawn(&mut tasks, &state, feature, reader, &key.1, &reads, plan);
                        keys.insert(task.task.id(), key.clone());
                        running.insert(key, task);
                    }
                }
            }
        }
        watchdog(
            &mut running,
            &mut keys,
            &mut tasks,
            &state,
            &readers,
            &reads,
        );
    }
    tasks.shutdown().await;
    Ok(())
}

/// Each served DSP's plan for each reader: none while the reader's feature is off there or its
/// schedule isn't set, or why it couldn't be planned.
fn plans(
    db: &db::Store,
    readers: &[(&'static Feature, &'static dyn Reads)],
) -> Result<Vec<(Key, Result<Option<Plan>>)>> {
    let mut planned = Vec::new();
    for dsp in db.served_dsps()? {
        for (index, (feature, reader)) in readers.iter().enumerate() {
            let plan = plan(db, &dsp.id, &dsp.timezone, feature, *reader);
            planned.push(((index, dsp.id.clone()), plan));
        }
    }
    Ok(planned)
}
/// The DSP's plan for `reader`, where it is: none while the reader's feature is off there or its
/// schedule isn't set.
fn plan(
    db: &db::Store,
    dsp: &str,
    timezone: &str,
    feature: &Feature,
    reader: &dyn Reads,
) -> Result<Option<Plan>> {
    let schedule = if db.feature_enabled(dsp, feature.switch.id)? {
        reader.schedule(db, dsp)?
    } else {
        None
    };
    let timezone = crate::foundation::clock::zone(timezone)?;
    Ok(schedule.map(|schedule| Plan { schedule, timezone }))
}
/// How long `plan`'s reads may wait and run, in milliseconds.
fn timeout(plan: &Plan) -> i64 {
    plan.timeout().as_millis() as i64
}

fn spawn(
    tasks: &mut JoinSet<()>,
    state: &Arc<State>,
    feature: &'static Feature,
    reader: &'static dyn Reads,
    dsp: &str,
    reads: &Arc<Semaphore>,
    plan: Plan,
) -> Running {
    let timeout = timeout(&plan);
    let (plans, receiver) = watch::channel(Some(plan));
    let progress = Arc::new(AtomicI64::new(now()));
    let task = task::Task {
        state: state.clone(),
        feature,
        reader,
        dsp: dsp.to_owned(),
        reads: reads.clone(),
        progress: progress.clone(),
    };
    let task = tasks.spawn(State::patiently(task::run(task, receiver)));
    Running {
        plans,
        timeout,
        progress,
        task,
    }
}

/// Stops each task that has been busy for `STALLED_AFTER` of its timeouts, which lets go of
/// its turn to read, and starts it again, with its memory made anew, while its DSP still reads:
/// that DSP alone.
fn watchdog(
    running: &mut HashMap<Key, Running>,
    keys: &mut HashMap<Id, Key>,
    tasks: &mut JoinSet<()>,
    state: &Arc<State>,
    readers: &[(&'static Feature, &'static dyn Reads)],
    reads: &Arc<Semaphore>,
) {
    let now = now();
    for (key, stalled) in running.iter_mut() {
        let (feature, reader) = readers[key.0];
        if now - stalled.progress.load(Ordering::Acquire) <= STALLED_AFTER * stalled.timeout {
            continue;
        }
        observability::event(
            "warn",
            "live.stalled",
            json!({"reader":reader.id(),"dspId":key.1}),
        );
        stalled.task.abort();
        let plan = stalled.plans.borrow().clone();
        match plan {
            Some(plan) => {
                keys.remove(&stalled.task.id());
                *stalled = spawn(tasks, state, feature, reader, &key.1, reads, plan);
                keys.insert(stalled.task.id(), key.clone());
            }
            // One that no longer reads goes as its task ends.
            None => stalled.progress.store(WAITING, Ordering::Release),
        }
    }
}
