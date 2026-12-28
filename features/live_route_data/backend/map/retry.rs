//! The DSP turn serializes probes. A successful list refresh can restore a
//! session, but is not evidence that the itinerary or task service recovered.
use super::{Code, Failure, cache::Enrichment, unavailable};
use std::{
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
}

impl Gate {
    // Check after acquiring the turn. Queued viewers share the first error,
    // just as they share a successful read, without sharing caller authority.
    pub(super) async fn run<T>(
        &self,
        assignment: &Arc<Enrichment>,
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
                state.retries.retain(|retry| !retry.load.ptr_eq(&load));
                state.recent.clear();
                state.pause = None;
            }
            Err(Failure::Unavailable(err)) if err.is(Code::ProviderUnavailable) => {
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
                    return Err(Failure::Stopped(unavailable()));
                }
            }
            // A bad itinerary is a response from a working service.
            Err(Failure::Invalid | Failure::Unavailable(_)) => {
                state.recent.clear();
                state.pause = None;
            }
            // Cancellation, sign-in, challenge and throttling have their own handling.
            _ => {}
        }
        result
    }
}

#[cfg(test)]
#[path = "../../tests/backend/retry.rs"]
mod tests;
