//! The DSP turn serializes probes. List refreshes don't prove that the
//! itinerary or task service recovered. Account admission stays in Cortex.
use super::{Code, Failure, cache::Enrichment, routes::TaskDetailQuery, unavailable};
use std::{
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::time::{Instant, timeout_at};

#[derive(Default)]
pub(super) struct Protection {
    pub itineraries: Gate,
    pub tasks: Gate,
}

#[derive(Default)]
pub(super) struct Gate(Mutex<State>);

#[derive(Default)]
struct State {
    scheduled: Failures,
    stops: Failures,
    batches: Batches,
}

struct Retry {
    load: Weak<Enrichment>,
    attempts: u32,
    until: Instant,
    skip: usize,
}

#[derive(Default)]
struct Failures {
    retries: Vec<Retry>,
    // Only distinct loads failing close together suggest a service outage.
    recent: Vec<(Weak<Enrichment>, Instant)>,
    pause: Option<Instant>,
    probes: u32,
}

#[derive(Default)]
struct Batches {
    failed: u64,
    tasks: u64,
    loads: Vec<Weak<Enrichment>>,
    recovered: u64,
    stops: Meter,
    background: Meter,
}

#[derive(Default)]
struct Meter {
    items: u64,
    elapsed_ms: u64,
    blocked: u64,
    // 1–12, 13–25 and 26–50 tasks, by outcome.
    answered: [u64; 3],
    failed: [u64; 3],
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Lane {
    Stop,
    Background,
}

impl State {
    fn failures(&mut self, lane: Option<Lane>) -> &mut Failures {
        if lane == Some(Lane::Stop) {
            &mut self.stops
        } else {
            &mut self.scheduled
        }
    }
}

impl Batches {
    fn meter(&mut self, lane: Lane) -> &mut Meter {
        match lane {
            Lane::Stop => &mut self.stops,
            Lane::Background => &mut self.background,
        }
    }
}

const LIMIT: usize = 50;

fn provider_failure(error: &dispatch_core::Error, lane: Option<Lane>) -> bool {
    error.is(Code::ProviderUnavailable)
        || (lane.is_some() && error.is(Code::new("cortex_content_incomplete")))
}

/// Each pass visits a task at most once. Only a disjoint slice of the
/// original request can proceed after a transient error. Two such errors
/// end the pass, even for a route with hundreds of parcels.
pub(super) struct Pass<'a> {
    gate: &'a Gate,
    load: &'a Arc<Enrichment>,
    lane: Lane,
    remaining: &'a [TaskDetailQuery],
    limit: usize,
    failures: usize,
}

impl<'a> Pass<'a> {
    pub(super) fn next(&mut self) -> Option<&'a [TaskDetailQuery]> {
        let first = self.remaining.first()?;
        // Cortex may omit taskType. Never mix pickups and deliveries.
        let size = self
            .remaining
            .iter()
            .take(self.limit)
            .take_while(|q| q.task_type == first.task_type)
            .count();
        let (chunk, rest) = self.remaining.split_at(size);
        self.remaining = rest;
        Some(chunk)
    }

    // Reserve the last second of the stop budget for revalidating access and
    // returning earlier answers. Admission and decoding can stall too, so
    // bound the whole read as well as the native download.
    pub(super) async fn read_stop<T, F>(
        &mut self,
        size: usize,
        until: Instant,
        request: impl FnOnce(Instant) -> F,
    ) -> Result<Option<T>, Failure>
    where
        F: Future<Output = Result<T, Failure>>,
    {
        let deadline = until - Duration::from_secs(1);
        if Instant::now() < deadline {
            match timeout_at(deadline, self.read(size, request(deadline))).await {
                // Native admission checks its deadline after checking authority.
                // Its expiry can win the race with our timer on the same poll.
                Ok(Err(Failure::Stopped(error)))
                    if error.is(Code::ProviderUnavailable) && Instant::now() >= deadline => {}
                Ok(result) => return result,
                Err(_) => {}
            }
        }
        self.remaining = &[];
        Ok(None)
    }

    pub(super) async fn read<T>(
        &mut self,
        size: usize,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<Option<T>, Failure> {
        let result = self
            .gate
            .request(self.load, Some(self.lane), size, self.failures > 0, request)
            .await;
        match result {
            Err(Failure::Unavailable(err)) if provider_failure(&err, Some(self.lane)) => {
                self.limit = (self.limit / 2).max(12);
                self.failures += 1;
                if self.failures >= 2 {
                    self.remaining = &[];
                }
                Ok(None)
            }
            Err(Failure::Unavailable(err)) if err.is(super::UNAVAILABLE) => {
                self.remaining = &[];
                Ok(None)
            }
            other => other.map(Some),
        }
    }
}

impl Gate {
    pub(super) fn counts(&self) -> dispatch_core::manifest::Counts {
        let b = std::mem::take(&mut self.0.lock().expect("Cortex retry").batches);
        let mut counts = vec![
            ("task_batches_failed", b.failed),
            ("task_failed_batch_items", b.tasks),
            ("task_failed_loads", b.loads.len() as u64),
            ("task_loads_recovered", b.recovered),
        ];
        let (s, b) = (b.stops, b.background);
        counts.extend(
            [
                ("task_stop_items", s.items),
                ("task_stop_ms", s.elapsed_ms),
                ("task_stop_blocked", s.blocked),
                ("task_stop_ok_1_12", s.answered[0]),
                ("task_stop_ok_13_25", s.answered[1]),
                ("task_stop_ok_26_50", s.answered[2]),
                ("task_stop_failed_1_12", s.failed[0]),
                ("task_stop_failed_13_25", s.failed[1]),
                ("task_stop_failed_26_50", s.failed[2]),
                ("task_bg_items", b.items),
                ("task_bg_ms", b.elapsed_ms),
                ("task_bg_blocked", b.blocked),
                ("task_bg_ok_1_12", b.answered[0]),
                ("task_bg_ok_13_25", b.answered[1]),
                ("task_bg_ok_26_50", b.answered[2]),
                ("task_bg_failed_1_12", b.failed[0]),
                ("task_bg_failed_13_25", b.failed[1]),
                ("task_bg_failed_26_50", b.failed[2]),
            ]
            .into_iter()
            .filter(|&(_, value)| value > 0),
        );
        counts
    }

    pub(super) fn pass<'a>(
        &'a self,
        load: &'a Arc<Enrichment>,
        lane: Lane,
        queries: &'a mut [TaskDetailQuery],
    ) -> Pass<'a> {
        let mut limit = LIMIT;
        let mut state = self.0.lock().expect("Cortex retry");
        if !queries.is_empty()
            && let Some(retry) = state.failures(Some(lane)).retry(&Arc::downgrade(load))
        {
            limit >>= (retry.attempts + 1).min(2);
            // Don't strand the tail behind a persistently bad prefix. Only
            // rotate the current, deduplicated list of unanswered tasks.
            queries.rotate_left(retry.skip % queries.len());
        }
        Pass {
            gate: self,
            load,
            lane,
            remaining: queries,
            limit,
            failures: 0,
        }
    }

    // During an outage probe a different eligible load first. Prefer untried
    // loads, then the oldest failure. Break ties independently of list order.
    pub(super) fn next_batch<'a>(
        &self,
        mut eligible: impl Iterator<Item = &'a super::shape::Driver>,
    ) -> Option<&'a super::shape::Driver> {
        let state = self.0.lock().expect("Cortex retry");
        let Some(pause) = state.scheduled.pause else {
            return eligible.next();
        };
        if Instant::now() < pause {
            return None;
        }
        let ties = RandomState::new();
        eligible.min_by_key(|driver| {
            let last = state.scheduled.retry(&Arc::downgrade(&driver.enrichment));
            (last.map(|r| r.until), ties.hash_one(driver.id()))
        })
    }

    pub(super) async fn run<T>(
        &self,
        assignment: &Arc<Enrichment>,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        self.request(assignment, None, 0, false, request).await
    }

    // Check after acquiring the turn. Queued viewers share the first error,
    // just as they share a successful read, without sharing caller authority.
    pub(super) async fn request<T>(
        &self,
        assignment: &Arc<Enrichment>,
        lane: Option<Lane>,
        size: usize,
        continuation: bool,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let load = Arc::downgrade(assignment);
        let start = Instant::now();
        {
            let mut state = self.0.lock().expect("Cortex retry");
            let failures = state.failures(lane);
            failures
                .retries
                .retain(|retry| retry.load.strong_count() > 0);
            let paused = failures.pause.is_some_and(|until| start < until);
            if paused || (!continuation && failures.retry(&load).is_some_and(|r| start < r.until)) {
                if let Some(lane) = lane {
                    state.batches.meter(lane).blocked += 1;
                }
                return Err(if paused && lane != Some(Lane::Stop) {
                    Failure::Stopped(unavailable())
                } else {
                    Failure::Unavailable(unavailable())
                });
            }
        }
        let result = request.await;
        let mut state = self.0.lock().expect("Cortex retry");
        let provider_error =
            matches!(&result, Err(Failure::Unavailable(e)) if provider_failure(e, lane));
        if let Some(lane) = lane
            && (result.is_ok() || provider_error)
        {
            let meter = state.batches.meter(lane);
            meter.items += size as u64;
            meter.elapsed_ms += start.elapsed().as_millis() as u64;
            let bucket = usize::from(size > 12) + usize::from(size > 25);
            if provider_error {
                meter.failed[bucket] += 1;
                let b = &mut state.batches;
                b.failed += 1;
                b.tasks += size as u64;
                if !b.loads.iter().any(|l| l.ptr_eq(&load)) {
                    b.loads.push(load.clone());
                }
            } else {
                meter.answered[bucket] += 1;
            }
        }
        if provider_error {
            if state
                .failures(lane)
                .fail(load, size, lane == Some(Lane::Background))
                && lane != Some(Lane::Stop)
            {
                return Err(Failure::Stopped(unavailable()));
            }
        } else if result.is_ok() {
            // A disjoint answer is useful, but doesn't prove the failed slice
            // recovered. Keep its delay and smaller size for the next turn.
            let mut recovered = state.failures(lane).answered(&load, continuation);
            if lane == Some(Lane::Stop) {
                recovered |= state.scheduled.answered(&load, continuation);
            }
            if lane.is_some() && recovered {
                state.batches.recovered += 1;
            }
        } else if matches!(result, Err(Failure::Invalid | Failure::Unavailable(_))) {
            state.failures(lane).resume();
        }
        result
    }
}

impl Failures {
    fn retry(&self, load: &Weak<Enrichment>) -> Option<&Retry> {
        self.retries.iter().find(|r| r.load.ptr_eq(load))
    }

    fn fail(&mut self, load: Weak<Enrichment>, size: usize, background: bool) -> bool {
        let now = Instant::now();
        let (attempts, skip) = self
            .retries
            .iter()
            .position(|r| r.load.ptr_eq(&load))
            .map_or((0, 0), |i| {
                let previous = self.retries.swap_remove(i);
                ((previous.attempts + 1).min(4), previous.skip)
            });
        self.retries.push(Retry {
            load: load.clone(),
            attempts,
            skip: skip.saturating_add(size),
            until: now + Duration::from_secs((1 << attempts).min(15)),
        });
        self.recent.retain(|(prior, at)| {
            !prior.ptr_eq(&load) && now.duration_since(*at) < Duration::from_secs(30)
        });
        self.recent.push((load, now));
        if self.pause.is_none() && self.recent.len() < 3 {
            return false;
        }
        let seconds = if background {
            self.probes = (self.probes + 1).min(5);
            30 << self.probes.saturating_sub(3)
        } else {
            15
        };
        self.pause = Some(now + Duration::from_secs(seconds));
        true
    }

    fn answered(&mut self, load: &Weak<Enrichment>, continuation: bool) -> bool {
        self.resume();
        if continuation {
            return false;
        }
        let before = self.retries.len();
        self.retries.retain(|r| !r.load.ptr_eq(load));
        before != self.retries.len()
    }

    fn resume(&mut self) {
        self.recent.clear();
        self.pause = None;
        self.probes = 0;
    }
}

#[cfg(test)]
#[path = "../../tests/backend/retry.rs"]
mod tests;
