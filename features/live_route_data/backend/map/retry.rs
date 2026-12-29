//! The DSP turn serializes probes. A successful list refresh can restore a
//! session, but is not evidence that the itinerary or task service recovered.
use super::{Code, Failure, cache::Enrichment, unavailable};
use std::{
    hash::{BuildHasher, RandomState},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};
use tokio::time::Instant;

#[derive(Default)]
pub(super) struct Protection {
    pub itineraries: Gate,
    pub tasks: Gate,
}

#[derive(Default)]
pub(super) struct Gate(Mutex<Failures>);

struct Retry {
    load: Weak<Enrichment>,
    attempts: u32,
    until: Instant,
}

#[derive(Default)]
struct Failures {
    retries: Vec<Retry>,
    // Only distinct loads failing close together suggest a service outage.
    recent: Vec<(Weak<Enrichment>, Instant)>,
    pause: Option<Instant>,
    // Only scheduled task lookups back off beyond the shared 15-second pause.
    probes: u32,
    background: Option<Instant>,
    batches: Batches,
}

#[derive(Default)]
struct Batches {
    failed: u64,
    tasks: u64,
    loads: Vec<Weak<Enrichment>>,
    recovered: u64,
}

#[derive(Clone, Copy)]
pub(super) enum Batch {
    Stop(usize),
    Background(usize),
}

impl Gate {
    pub(super) fn counts(&self) -> dispatch_core::manifest::Counts {
        let b = std::mem::take(&mut self.0.lock().expect("Cortex retry").batches);
        vec![
            ("task_batches_failed", b.failed),
            ("task_failed_batch_items", b.tasks),
            ("task_failed_loads", b.loads.len() as u64),
            ("task_loads_recovered", b.recovered),
        ]
    }

    // During an outage probe a different eligible load first. Prefer untried
    // loads, then the oldest failure. Break ties independently of list order
    // so a cluster of bad routes can't hold up the rest of the fleet.
    pub(super) fn next_batch<'a>(
        &self,
        mut eligible: impl Iterator<Item = &'a super::shape::Driver>,
    ) -> Option<&'a super::shape::Driver> {
        let state = self.0.lock().expect("Cortex retry");
        let Some(pause) = state.pause else {
            return eligible.next();
        };
        let now = Instant::now();
        if now < pause || state.background.is_some_and(|at| now < at) {
            return None;
        }
        let ties = RandomState::new();
        eligible.min_by_key(|driver| {
            let load = Arc::downgrade(&driver.enrichment);
            let last = state.retries.iter().find(|r| r.load.ptr_eq(&load));
            (last.map(|r| r.until), ties.hash_one(driver.id()))
        })
    }

    // Check after acquiring the turn. Queued viewers share the first error,
    // just as they share a successful read, without sharing caller authority.
    pub(super) async fn run<T>(
        &self,
        assignment: &Arc<Enrichment>,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        self.request(assignment, None, request).await
    }

    pub(super) async fn batch<T>(
        &self,
        assignment: &Arc<Enrichment>,
        batch: Batch,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        self.request(assignment, Some(batch), request).await
    }

    async fn request<T>(
        &self,
        assignment: &Arc<Enrichment>,
        batch: Option<Batch>,
        request: impl Future<Output = Result<T, Failure>>,
    ) -> Result<T, Failure> {
        let load = Arc::downgrade(assignment);
        {
            let mut state = self.0.lock().expect("Cortex retry");
            if state.pause.is_some_and(|until| Instant::now() < until) {
                return Err(Failure::Stopped(unavailable()));
            }
            state.retries.retain(|retry| retry.load.strong_count() > 0);
            if state
                .retries
                .iter()
                .any(|retry| retry.load.ptr_eq(&load) && retry.until > Instant::now())
            {
                return Err(Failure::Unavailable(unavailable()));
            }
        }
        let result = request.await;
        let mut state = self.0.lock().expect("Cortex retry");
        match &result {
            Ok(_) => {
                if batch.is_some() && state.retries.iter().any(|r| r.load.ptr_eq(&load)) {
                    state.batches.recovered += 1;
                }
                state.retries.retain(|retry| !retry.load.ptr_eq(&load));
                state.resume();
            }
            Err(Failure::Unavailable(err)) if err.is(Code::ProviderUnavailable) => {
                if let Some(Batch::Stop(size) | Batch::Background(size)) = batch {
                    let b = &mut state.batches;
                    b.failed += 1;
                    b.tasks += size as u64;
                    if !b.loads.iter().any(|l| l.ptr_eq(&load)) {
                        b.loads.push(load.clone());
                    }
                }
                let now = Instant::now();
                let attempts = state
                    .retries
                    .iter()
                    .position(|r| r.load.ptr_eq(&load))
                    .map_or(0, |i| (state.retries.swap_remove(i).attempts + 1).min(4));
                state.retries.push(Retry {
                    load: load.clone(),
                    attempts,
                    until: now + Duration::from_secs((1 << attempts).min(15)),
                });
                state.recent.retain(|(prior, at)| {
                    !prior.ptr_eq(&load) && now.duration_since(*at) < Duration::from_secs(30)
                });
                state.recent.push((load, now));
                if state.pause.is_some() || state.recent.len() >= 3 {
                    state.pause = Some(now + Duration::from_secs(15));
                    if matches!(batch, Some(Batch::Background(_))) {
                        state.probes = (state.probes + 1).min(5);
                        let seconds = 30 << state.probes.saturating_sub(3);
                        state.background = Some(now + Duration::from_secs(seconds));
                    }
                    return Err(Failure::Stopped(unavailable()));
                }
            }
            // A bad itinerary is a response from a working service.
            Err(Failure::Invalid | Failure::Unavailable(_)) => {
                state.resume();
            }
            // Cancellation, sign-in, challenge and throttling have their own handling.
            _ => {}
        }
        result
    }
}

impl Failures {
    fn resume(&mut self) {
        self.recent.clear();
        self.pause = None;
        self.background = None;
        self.probes = 0;
    }
}

#[cfg(test)]
#[path = "../../tests/backend/retry.rs"]
mod tests;
