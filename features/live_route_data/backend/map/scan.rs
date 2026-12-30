//! One scheduled and on-demand reader per DSP. Interactive requests always go first.
use super::{
    BG_STEP_DEADLINE, Day, READER, Roster, SWITCH, cache, current, overview, retry, shape,
    unavailable, updates,
};
use dispatch_core::{
    Code, Result, State,
    collection::browser::Pending,
    db::{self, Store},
    ensure,
    manifest::LiveReader,
};
use dispatch_cortex::{
    self as cortex,
    routes::{self, Failure},
};
use std::{
    collections::HashMap,
    sync::{Arc, atomic::Ordering},
};
use tokio::time::{Instant, timeout_at};

/// One worker prepares both fleet views and captures tote labels before
/// Cortex clears them. Both yield to interactive opens and account cooldown.
pub(super) fn start_scan(state: Arc<State>, dsp: String, day: Arc<Day>) {
    let mut scan = day.scan.lock().expect("background scan");
    if scan.running {
        scan.requested = true;
        return;
    }
    scan.running = true;
    drop(scan);
    tokio::spawn(async move {
        // Local fixtures serve explicit requests only. The scheduled reader
        // also prepares the fleet and captures totes without a viewer.
        let scheduled = !state.config.fixture;
        loop {
            scan_routes(&state, &dsp, &day, scheduled).await;
            let mut scan = day.scan.lock().expect("background scan");
            if !std::mem::take(&mut scan.requested) {
                scan.running = false;
                return;
            }
        }
    });
}

fn bg_authorized(
    db: &Store,
    state: &State,
    dsp: &str,
    roster: &Arc<Roster>,
    route_id: &str,
    transporter: &str,
) -> Result<()> {
    ensure(
        crate::enabled(db, dsp)? && db.feature_enabled(dsp, SWITCH)?,
        "live_routes_unavailable",
        503,
    )?;
    let schedule = READER.schedule(db, dsp)?.ok_or_else(unavailable)?;
    let cur = current(db, state, dsp, schedule)?.ok_or_else(unavailable)?;
    let same_route = cur
        .driver(route_id)
        .zip(roster.driver(route_id))
        .is_some_and(|(now, old)| {
            now.transporter == transporter && Arc::ptr_eq(&now.enrichment, &old.enrichment)
        });
    ensure(same_route, "live_routes_unavailable", 503)
}

pub(super) async fn scan_routes(state: &Arc<State>, dsp: &str, day: &Arc<Day>, scheduled: bool) {
    loop {
        if day.interactive_waiters.load(Ordering::Acquire) > 0 {
            return;
        }
        let roster = match day.latest.lock().expect("live roster").clone() {
            Some(r) => r,
            None => return,
        };
        // Reserve work only when the DSP turn is available. Foreground
        // requests interrupt the network step and restart the scan on exit.
        let Ok(turn) = day.turn.try_lock() else {
            return;
        };
        let next = day.scan.lock().expect("background scan").next_fleet_read;
        let work = roster.overview.lock().expect("stop overview").work(
            &roster.drivers,
            next,
            scheduled.then_some(&roster.shift),
        );
        let (driver, demand) = match work {
            Some(overview::Work::Wait(at)) => {
                drop(turn);
                tokio::time::sleep_until(at).await;
                continue;
            }
            Some(overview::Work::Read(driver, demand)) => (driver, Some(demand)),
            Some(overview::Work::Totes(driver)) => (driver, None),
            None => return,
        };
        let filling = demand.is_some();
        let outcome = snapshot_one_route(state, dsp, day, &roster, driver, demand).await;
        if filling {
            // Admission can take longer than the gap. Count from completion,
            // even if a new poll replaces the roster or a click interrupts us.
            day.scan.lock().expect("background scan").next_fleet_read =
                Some(Instant::now() + overview::SPACING);
        }
        // A partial run can still have captured several successful batches.
        roster.hydrate_cached_route(driver.id());
        match outcome {
            SnapshotOutcome::Done => {
                driver.enrichment.complete();
            }
            SnapshotOutcome::Recorded => {}
            SnapshotOutcome::Defer => {
                // A failed map refresh must not reset the tote plan.
                if !filling {
                    driver.enrichment.defer();
                }
            }
            SnapshotOutcome::Stop => return,
            SnapshotOutcome::Captcha => {
                let revision = roster.revision;
                drop(turn);
                let _ = state.left_to_owner(dsp, cortex::PROVIDER, revision).await;
                return;
            }
        }
        drop(turn);
        tokio::task::yield_now().await;
    }
}

enum SnapshotOutcome {
    Done,
    Recorded,
    Defer,
    Stop,
    Captcha,
}

enum BgStep<T> {
    Ready(T),
    Cancelled,
    TimedOut,
}

async fn bg_step<T, F>(day: &Day, deadline: Instant, fut: F) -> BgStep<T>
where
    F: std::future::Future<Output = T>,
{
    let notified = day.cancel_bg.notified();
    if day.interactive_waiters.load(Ordering::Acquire) > 0 {
        return BgStep::Cancelled;
    }
    tokio::select! {
        biased;
        _ = notified => BgStep::Cancelled,
        res = timeout_at(deadline, fut) => match res {
            Ok(value) => BgStep::Ready(value),
            Err(_) => BgStep::TimedOut,
        },
    }
}

async fn snapshot_one_route(
    state: &Arc<State>,
    dsp: &str,
    day: &Arc<Day>,
    roster: &Arc<Roster>,
    driver: &shape::Driver,
    demand: Option<overview::Demand>,
) -> SnapshotOutcome {
    let filling = demand.is_some();
    let viewer = match demand {
        Some(overview::Demand::Viewed(viewer)) => Some(viewer),
        Some(overview::Demand::Scheduled) | None => None,
    };
    let route_id = driver.id();
    let transporter = driver.transporter.as_str();
    let check = {
        let srv = state.clone();
        let dsp_id = dsp.to_owned();
        let roster = roster.clone();
        let route_id = route_id.to_owned();
        let transporter = transporter.to_owned();
        move || -> Pending<'static, ()> {
            let (srv, dsp_id, roster, route_id, transporter) = (
                srv.clone(),
                dsp_id.clone(),
                roster.clone(),
                route_id.clone(),
                transporter.clone(),
            );
            let viewer = viewer.clone();
            Box::pin(async move {
                let state = srv.clone();
                srv.read(move |db| {
                    if let Some(viewer) = viewer {
                        viewer.check(db, &dsp_id)?;
                    }
                    bg_authorized(db, &state, &dsp_id, &roster, &route_id, &transporter)
                })
                .await
            })
        }
    };

    if check().await.is_err() || day.interactive_waiters.load(Ordering::Acquire) > 0 {
        return SnapshotOutcome::Stop;
    }

    // Reuse an interactive read of this poll, and let an interactive open reuse our read.
    if !filling && let Some(tasks) = driver.enrichment.remaining(&roster.shift) {
        return snapshot_batches(state, day, roster, driver, tasks, &check).await;
    }
    if !filling && roster.has_route_index(route_id) {
        // A missing RMS identifier needs a future itinerary, not a guess.
        return SnapshotOutcome::Defer;
    }
    let capture = {
        let mut selected = roster.selected.lock().await;
        let Some(native) = selected.native.as_mut() else {
            return SnapshotOutcome::Stop;
        };
        if native.gate_constrained(&roster.scope) {
            return SnapshotOutcome::Stop;
        }
        let until = Instant::now() + BG_STEP_DEADLINE;
        let res = match bg_step(
            day,
            until,
            roster.shift.protection.itineraries.run(
                &driver.enrichment,
                native.read_one(&roster.scope, &check, route_id, transporter, until),
            ),
        )
        .await
        {
            BgStep::Ready(res) => res,
            BgStep::Cancelled => return SnapshotOutcome::Stop,
            BgStep::TimedOut => return SnapshotOutcome::Defer,
        };
        match res {
            Ok(capture) => capture,
            Err(Failure::Stopped(err)) if err.is(Code::CaptchaRequired) => {
                selected.native = None;
                roster.clear_cache();
                return SnapshotOutcome::Captcha;
            }
            Err(Failure::Throttled(_)) => {
                state.readers_wake.notify_one();
                return SnapshotOutcome::Stop;
            }
            Err(Failure::Stopped(_)) => return SnapshotOutcome::Stop,
            Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                selected.native = None;
                return SnapshotOutcome::Stop;
            }
            Err(_) => return SnapshotOutcome::Defer,
        }
    };

    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    let at = db::now();
    let shift = roster.shift.clone();
    let shaped = match tokio::task::spawn_blocking(move || shape::detail(capture, at, &shift)).await
    {
        Ok(Ok(shaped)) => shaped,
        _ => return SnapshotOutcome::Defer,
    };
    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    let detail = roster.remember(shaped, updates::Read::Background);
    // A poll can finish during the native read. Carry only the map projection
    // into the latest roster and only if this load survived every intervening poll.
    if let Some(current) = day.latest.lock().expect("live roster").as_ref()
        && !Arc::ptr_eq(current, roster)
        && let Some(now) = current.driver(route_id)
    {
        current
            .overview
            .lock()
            .expect("stop overview")
            .forward(&detail, driver, now);
    }
    if filling {
        return SnapshotOutcome::Recorded;
    }
    let Some(tasks) = driver.enrichment.remaining(&roster.shift) else {
        // remember recorded either completion or an ID retry.
        return SnapshotOutcome::Recorded;
    };
    snapshot_batches(state, day, roster, driver, tasks, &check).await
}

async fn snapshot_batches(
    state: &Arc<State>,
    day: &Day,
    roster: &Roster,
    driver: &shape::Driver,
    (rms_route_id, undelivered): cache::Work,
    check: &routes::Authority,
) -> SnapshotOutcome {
    let mut complete = true;
    let mut queries = roster.shift.missing_queries(&undelivered);
    let tracking_by_tr: HashMap<&str, &str> = undelivered
        .iter()
        .filter_map(|t| Some((t.query.as_ref()?.tr_id.as_str(), t.tracking.as_deref()?)))
        .collect();
    let mut pass = roster.shift.protection.tasks.pass(
        &driver.enrichment,
        retry::Lane::Background,
        &mut queries,
    );
    while let Some(chunk) = pass.next() {
        if day.interactive_waiters.load(Ordering::Acquire) > 0 || check().await.is_err() {
            return SnapshotOutcome::Stop;
        }
        let details = {
            let mut selected = roster.selected.lock().await;
            let Some(native) = selected.native.as_mut() else {
                return SnapshotOutcome::Stop;
            };
            if native.gate_constrained(&roster.scope) {
                return SnapshotOutcome::Stop;
            }
            let until = Instant::now() + BG_STEP_DEADLINE;
            let res = match bg_step(
                day,
                until,
                pass.read(
                    chunk.len(),
                    native.read_task_details(&roster.scope, check, &rms_route_id, chunk, until),
                ),
            )
            .await
            {
                BgStep::Ready(res) => res,
                BgStep::Cancelled => return SnapshotOutcome::Stop,
                BgStep::TimedOut => return SnapshotOutcome::Defer,
            };
            match res {
                Ok(Some(details)) => details,
                Ok(None) => {
                    complete = false;
                    continue;
                }
                Err(Failure::Stopped(err)) if err.is(Code::CaptchaRequired) => {
                    selected.native = None;
                    roster.clear_cache();
                    return SnapshotOutcome::Captcha;
                }
                Err(Failure::Stopped(_)) => return SnapshotOutcome::Stop,
                Err(Failure::Throttled(_)) => {
                    state.readers_wake.notify_one();
                    return SnapshotOutcome::Stop;
                }
                Err(Failure::SignedOut | Failure::Refused | Failure::NoKey) => {
                    selected.native = None;
                    return SnapshotOutcome::Stop;
                }
                Err(_) => return SnapshotOutcome::Defer,
            }
        };
        if check().await.is_err() {
            return SnapshotOutcome::Stop;
        }
        complete &= roster
            .shift
            .record_details(chunk, &details, &tracking_by_tr);
        tokio::task::yield_now().await;
    }
    if check().await.is_err() {
        return SnapshotOutcome::Stop;
    }
    if !complete || !roster.shift.confirmed(&undelivered) {
        return SnapshotOutcome::Defer;
    }
    SnapshotOutcome::Done
}
