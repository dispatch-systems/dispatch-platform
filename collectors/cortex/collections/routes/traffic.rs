//! Optional per-reader transfer counts. No URLs, identifiers, headers or bodies
//! enter the counters. Concurrent itinerary, list and GPS clients share one meter.
use super::protocol::{LOCATIONS, ROUTE_SUMMARIES, SUMMARIES, TR_DETAILS};
use dispatch_core::{
    collection::browser::http::{Wire, WireError},
    manifest::Counts,
};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
    time::Instant,
};

#[derive(Default, Clone)]
pub struct Traffic(Arc<Mutex<Meter>>);

#[derive(Default)]
struct Meter {
    failing: BTreeSet<&'static str>,
    totals: Totals,
}

#[derive(Default)]
struct Totals {
    requests: u64,
    sent: u64,
    received: u64,
    elapsed: u64,
    slowest: u64,
    failures: u64,
    interrupted: u64,
    recoveries: u64,
    throttled: u64,
    gps: u64,
    tasks: u64,
    task_http_500: u64,
    task_other_5xx: u64,
    task_http_4xx: u64,
    task_no_status: u64,
    itineraries: u64,
}

impl Traffic {
    /// One interval, with outstanding failures tracked across interval boundaries.
    pub fn take(&self) -> Counts {
        let t = std::mem::take(&mut self.0.lock().expect("route traffic").totals);
        if t.requests == 0 {
            return Vec::new();
        }
        vec![
            ("native_requests", t.requests),
            ("native_sent_bytes", t.sent),
            ("native_received_bytes", t.received),
            ("native_total_ms", t.elapsed),
            ("native_max_ms", t.slowest),
            ("native_failures", t.failures),
            ("native_interrupted", t.interrupted),
            ("native_recoveries", t.recoveries),
            ("native_throttled", t.throttled),
            ("gps_requests", t.gps),
            ("task_requests", t.tasks),
            ("task_http_500", t.task_http_500),
            ("task_other_5xx", t.task_other_5xx),
            ("task_http_4xx", t.task_http_4xx),
            ("task_no_status", t.task_no_status),
            ("itinerary_requests", t.itineraries),
        ]
    }
}

struct Attempt<'a> {
    traffic: &'a Traffic,
    kind: &'static str,
    start: Instant,
    sent: u64,
    outcome: Option<Result<usize, Option<u16>>>,
}
impl Drop for Attempt<'_> {
    fn drop(&mut self) {
        let mut meter = self.traffic.0.lock().expect("route traffic");
        let elapsed = self.start.elapsed().as_millis() as u64;
        let Meter { totals: t, failing } = &mut *meter;
        t.requests += 1;
        t.sent += self.sent;
        t.elapsed += elapsed;
        t.slowest = t.slowest.max(elapsed);
        match self.kind {
            LOCATIONS => t.gps += 1,
            TR_DETAILS => t.tasks += 1,
            "itinerary" => t.itineraries += 1,
            _ => (),
        }
        match self.outcome {
            Some(Ok(received)) => {
                t.received += received as u64;
                t.recoveries += u64::from(failing.remove(self.kind));
            }
            Some(Err(status)) => {
                t.failures += 1;
                if self.kind == TR_DETAILS {
                    match status {
                        Some(500) => t.task_http_500 += 1,
                        Some(501..=599) => t.task_other_5xx += 1,
                        Some(400..=499) => t.task_http_4xx += 1,
                        None => t.task_no_status += 1,
                        _ => (),
                    }
                }
                t.throttled += u64::from(status == Some(429));
                failing.insert(self.kind);
            }
            None => t.interrupted += 1,
        }
    }
}

/// Called after account admission, including retries and session-key refreshes.
pub(super) async fn measure(
    traffic: Option<&Traffic>,
    endpoint: &str,
    sent: usize,
    request: impl Future<Output = Result<Wire, WireError>>,
) -> Result<Wire, WireError> {
    let Some(traffic) = traffic else {
        return request.await;
    };
    let kind = match endpoint {
        LOCATIONS => LOCATIONS,
        TR_DETAILS => TR_DETAILS,
        SUMMARIES => SUMMARIES,
        ROUTE_SUMMARIES => ROUTE_SUMMARIES,
        "key" => "key",
        _ => "itinerary",
    };
    let mut attempt = Attempt {
        traffic,
        kind,
        start: Instant::now(),
        sent: sent as u64,
        outcome: None,
    };
    let reply = request.await;
    attempt.outcome = Some(reply.as_ref().map(Wire::encoded_len).map_err(|e| e.status));
    reply
}
