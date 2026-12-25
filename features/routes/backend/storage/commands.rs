//! Collection requests, queue scheduling, inactive staging and publication commands.
use super::RoutesStore;
use crate::backend::{
    ADAPTER_VERSION, BACKFILL_DAYS, MAX_DAYS_PER_REQUEST, MAX_JOBS_PER_RUN, changed, live,
    publishing::{Writes, publish_day, write_itinerary, write_raw, write_routes, write_shared},
    scope::{day_allowed, default_day, retention_start, routes_request, routes_today},
    shaping::{PreparedItinerary, PreparedResponse},
    staging::Staged,
};
use dispatch_core::{
    Result,
    accounts::Asker,
    db::{Store, at},
    ensure,
};
use dispatch_cortex::{
    self as cortex,
    routes::{Capture, Collection, Mode},
};
use jiff::ToSpan;
use rusqlite::params;
use serde_json::Value;

/// Queues `days` days ending at `day`, or the default day of `mode`, answering with
/// the jobs. A day already queued under `key` answers the same job.
pub(super) fn enqueue_routes(
    store: &Store,
    id: &str,
    actor: Option<Asker<'_>>,
    key: &str,
    day: Option<&str>,
    mode: Mode,
    days: i64,
) -> Result<Value> {
    ensure(
        (1..=MAX_DAYS_PER_REQUEST).contains(&days),
        "invalid_input",
        400,
    )?;
    let today = routes_today(store, id)?;
    let last = day
        .map(str::to_owned)
        .unwrap_or_else(|| default_day(mode, today));
    day_allowed(mode, &last, today)?;
    ensure(days == 1 || mode == Mode::Final, "invalid_input", 400)?;
    // A day the retention window has passed would be deleted again within the hour.
    if let Some(start) = retention_start(store, id)? {
        let first = dispatch_core::foundation::clock::date(&last)? - (days - 1).days();
        ensure(first >= start, "routes_day_outside_retention", 400)?;
    }
    let last_date = dispatch_core::foundation::clock::date(&last)?;
    let requests = (0..days)
        .map(|back| {
            let day = (last_date - back.days()).to_string();
            let suffix = if days == 1 {
                String::new()
            } else {
                format!(":{day}")
            };
            Ok((
                format!("{key}{suffix}"),
                cortex::PROVIDER,
                routes_request(store, id, &day, mode)?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    let jobs = store.enqueue_batch(id, actor, &requests)?;
    Ok(serde_json::to_value(jobs)?)
}

pub(super) fn routes_schedule_ready(store: &Store, id: &str) -> Result<()> {
    ensure(
        !store.profile(id)?.station_code.is_empty(),
        "routes_station_required",
        409,
    )
}

/// The days a scheduled run collects in `mode`: a snapshot of today; or as final,
/// yesterday and recent days without a final publication, newest first. A snapshot of
/// a day leaves its final read to the first run after it ends.
pub(super) fn routes_jobs(store: &Store, id: &str, mode: Mode) -> Result<Vec<(String, Value)>> {
    let today = routes_today(store, id)?;
    if mode == Mode::Snapshot {
        let day = today.to_string();
        return Ok(vec![(
            format!("routes:{day}"),
            routes_request(store, id, &day, mode)?,
        )]);
    }
    let station = store.profile(id)?.station_code;
    let db = store.routes_db(id)?;
    let mut jobs = Vec::new();
    for back in 1..=(BACKFILL_DAYS as i64) {
        let day = (today - back.days()).to_string();
        let published = db.one(
            "SELECT id FROM route_publications WHERE day=? AND station=? AND mode='final' AND active=1",
            [&day, &station],
        )?;
        if published.is_none() {
            jobs.push((
                format!("routes:{day}"),
                routes_request(store, id, &day, Mode::Final)?,
            ));
            if jobs.len() >= MAX_JOBS_PER_RUN {
                break;
            }
        }
    }
    Ok(jobs)
}

/// Starts a day's inactive publication for `job`: the publication row, both lists'
/// responses, prepared before its database turn, and the planned routes.
/// `lists` is the validated capture with its itineraries taken out; `itineraries`
/// is how many it had.
pub(in crate::backend) fn stage_prepared_routes_start(
    store: &Store,
    id: &str,
    job: &str,
    lists: &Capture,
    itineraries: usize,
    responses: &[PreparedResponse],
) -> Result<Staged> {
    let capture = lists;
    let db = store.routes_db(id)?;
    let publication = dispatch_core::foundation::crypto::id("routes")?;
    let routes = capture.route_summaries["rmsRouteSummaries"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let day = capture.scope.date.as_str();
    db.transaction(|| {
        // The job's ID is freed for this attempt. A day an attempt before it left staged is handed
        // to `sweep_routes`, which deletes it in small steps; one it made the day's read, as when
        // the server stopped before the job ended, stays that until this attempt's is published.
        db.exec(
            "UPDATE route_publications SET job_id=job_id||':abandoned:'||id WHERE job_id=?",
            [job],
        )?;
        db.0.prepare_cached(
            "INSERT INTO route_publications(id,job_id,day,station,service_area_id,provider,timezone,mode,\
             started_at,collected_at,active,route_count,itinerary_count,stop_count,task_count,adapter_version,\
             tasks_pruned) VALUES (?,?,?,?,?,?,?,?,?,?,0,?,?,0,0,?,1)",
        )?
        .execute(params![
            publication,
            job,
            day,
            capture.scope.station,
            capture.scope.service_area_id,
            capture.scope.provider,
            capture.scope.timezone,
            capture.mode.as_str(),
            at(capture.started_at),
            at(capture.finished_at),
            routes.len() as i64,
            itineraries as i64,
            ADAPTER_VERSION
        ])?;
        write_routes(&db, Writes::Staged, &publication, day, routes)?;
        for response in responses {
            write_raw(&db, Writes::Staged, &publication, response.name, response.bytes, &response.body)?;
        }
        Ok(())
    })?;
    Ok(Staged {
        collection: Collection::Routes,
        publication,
        day: day.into(),
        station: capture.scope.station.clone(),
        service_area_id: capture.scope.service_area_id.clone(),
        provider: capture.scope.provider.clone(),
        itineraries,
    })
}

/// Adds shaped itineraries to a staged publication, in order, in one short transaction.
pub(super) fn stage_routes_itineraries(
    store: &Store,
    id: &str,
    staged: &Staged,
    itineraries: &[PreparedItinerary],
) -> Result<()> {
    let db = store.routes_db(id)?;
    db.transaction(|| {
        ensure(
            db.one(
                "SELECT id FROM route_publications WHERE id=? AND active=0",
                [&staged.publication],
            )?
            .is_some(),
            "routes_capture_invalid",
            502,
        )?;
        let (mut stops, mut tasks) = (0, 0);
        for itinerary in itineraries {
            write_itinerary(&db, Writes::Staged, &staged.publication, &staged.day, itinerary)?;
            write_shared(&db, Writes::Staged, &staged.publication, &staged.day, itinerary)?;
            write_raw(
                &db,
                Writes::Staged,
                &staged.publication,
                &format!("itinerary:{}", itinerary.id),
                itinerary.raw_bytes,
                &itinerary.raw,
            )?;
            stops += itinerary.stops.len();
            tasks += itinerary.tasks.len();
        }
        db.exec(
            "UPDATE route_publications SET stop_count=stop_count+?,task_count=task_count+? WHERE id=?",
            params![stops as i64, tasks as i64, staged.publication],
        )?;
        Ok(())
    })
}

/// Makes a staged day the day's read if it was collected later than the one the day has
/// (`publish_day`), with the work phones live route data keeps of the day. The job a stopped live
/// day queued (`live::collect_live_day`) empties live route data of it with that, whichever read is
/// the day's. A day either changed is noted, to tell of (`changed`). Answers whether it is the
/// day's read now. Refused, it leaves both as they were.
pub(super) fn publish_routes(store: &Store, id: &str, job: &str, staged: &Staged) -> Result<bool> {
    let (routes, live) = (&*store.routes_db(id)?, &*store.routes_live_db(id)?);
    let day = &staged.day;
    let stopped = live::stopped(&store.job_row(job, Some(id))?, day);
    live.transaction(|| {
        let phones = live::phones(live, staged)?;
        let ended = stopped && live::end(live, day)?;
        routes.transaction(|| {
            let current = publish_day(routes, job, staged, phones)?;
            if current || ended {
                changed::note(routes, day)?;
            }
            Ok(current)
        })
    })
}
