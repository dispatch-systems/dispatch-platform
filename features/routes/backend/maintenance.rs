//! Routes' upkeep: retiring route data past each DSP's retention window, letting go of the
//! responses of the days that have kept them long enough, deleting what no reader sees any more,
//! the rows only a release before kept of a day among it, telling of the days whose route data
//! changed that nothing told of, and extracting the work phones of saved days kept before Routes
//! kept them.
use super::{
    COLLECTION, RoutesStore, responses,
    scope::{retention_start, routes_today},
    storage::ROW_TABLES,
};
use dispatch_core::{
    Error, Result, State,
    db::{Db, Store},
    foundation::observability,
    manifest::{Maintenance, Upkeep},
};
use dispatch_cortex::routes::JOB_KIND;
use jiff::civil::Date;
use rusqlite::params;
use serde_json::json;
use std::{sync::Arc, time::Duration};

/// Retires route data past each DSP's retention window and lets go of a day's responses once
/// they're old enough (`responses::expire`), hourly, and deletes what no reader sees any more in
/// small steps, so the platform lock is never held for long; tells of each day noted changed and
/// not told of yet (`changed`); and extracts a few saved days' work phones from their stored
/// responses (`phone_backfill`).
pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60 * 60),
    run: clean,
};

fn failed(event: &str, error: &Error) {
    observability::event("error", event, json!({"error":error.code}));
}

fn clean(state: Arc<State>, expire: bool) -> Upkeep {
    Box::pin(async move {
        let dsps = state.read(|db| db.served_ids()).await;
        let dsps = match dsps {
            Ok(dsps) => dsps,
            Err(error) => return failed("routes_cleanup_failed", &error),
        };
        for dsp in dsps {
            // One disabled since the pass began waits, its days still to tell of, until it's
            // enabled; one disabled while its turn runs changes nothing after (`run_serving`).
            // Sweeping only lets go of what no reader sees.
            let id = dsp.clone();
            match state.read(move |db| db.serves_dsp(&id)).await {
                Ok(true) => {}
                Ok(false) => continue,
                Err(error) => {
                    failed("routes_cleanup_failed", &error);
                    continue;
                }
            }
            super::changed::tell(&state, &dsp).await;
            if let Err(error) = super::phone_backfill::extract(&state, &dsp).await {
                failed("routes_phones_failed", &error);
            }
            if expire {
                let id = dsp.clone();
                if let Err(error) = state
                    .run_serving(dsp.clone(), super::DOMAIN, move |db| db.expire_routes(&id))
                    .await
                {
                    failed("routes_expiry_failed", &error);
                }
            }
            // A day of rows is a few dozen steps; the rest waits for the next minute. No page
            // waits for them, as none reads what is inactive.
            let mut selected = None;
            for _ in 0..200 {
                let id = dsp.clone();
                match state
                    .run_unpublished(dsp.clone(), move |db| {
                        let more = sweep_routes_step(db, &id, &mut selected)?;
                        Ok((more, selected))
                    })
                    .await
                {
                    Ok((true, next)) => selected = next,
                    Ok((false, _)) => break,
                    Err(error) => {
                        failed("routes_cleanup_failed", &error);
                        break;
                    }
                }
            }
        }
    })
}

/// Retires the days a DSP's retention window has passed, if it has one, and lets go of the
/// responses of a day old enough (`responses::expire`). Neither while the routes feature is off,
/// so switching it off never deletes. Answers how many days were retired.
pub(super) fn expire_routes(store: &Store, id: &str) -> Result<usize> {
    if !store.feature_enabled(id, COLLECTION)? {
        return Ok(0);
    }
    let db = store.routes_db(id)?;
    let retired = match retention_start(store, id)? {
        Some(start) => retire(store, &db, id, start)?,
        None => 0,
    };
    responses::expire(&db, routes_today(store, id)?)?;
    Ok(retired)
}

/// Retires the days before `start`: they become inactive, and `sweep_routes` deletes them in
/// small steps. Drivers last seen before it go with them. Answers how many.
fn retire(store: &Store, db: &Db, id: &str, start: Date) -> Result<usize> {
    let start = start.to_string();
    let retired = db.transaction(|| {
        let retired = db.exec(
            "UPDATE route_publications SET active=0 WHERE active=1 AND day<?",
            [&start],
        )?;
        db.exec("DELETE FROM drivers WHERE last_seen_day<?", [&start])?;
        Ok(retired)
    })?;
    if retired > 0 {
        store.audit(None, Some(id), "routes.data_expired", &start)?;
    }
    Ok(retired)
}

/// The first adapter version whose publications have rows for no stop, and no package but those left
/// undelivered. One of the version before is trimmed to it (`trim_step`).
pub(super) const TRIMMED_SINCE: i64 = 4;
/// What goes of one, by table and in SQL.
const UNREAD: [(&str, &str); 3] = [
    ("package_days", "1"),
    ("stops", "1"),
    (
        "tasks",
        "NOT (active=1 AND task_type IS 'DROP_OFF' AND task_state IS NOT 'DELIVERED')",
    ),
];

/// Deletes a few of `publication`'s rows of `table` that are `unwanted`, in SQL: whether it had any.
fn delete_some(db: &Db, table: &str, publication: &str, unwanted: &str) -> Result<bool> {
    const BATCH: i64 = 2000;
    let deleted = db.exec(
        &format!(
            "DELETE FROM {table} WHERE rowid IN \
             (SELECT rowid FROM {table} WHERE publication_id=? AND {unwanted} LIMIT ?)"
        ),
        params![publication, BATCH],
    )?;
    Ok(deleted > 0)
}

/// Deletes a few of the rows a release before kept of a publication and nothing reads any more
/// (`UNREAD`), or marks it trimmed once it has none. Answers whether there was one to trim.
fn trim_step(db: &Db) -> Result<bool> {
    let untrimmed = db.one_as::<(String,)>(
        "SELECT id FROM route_publications WHERE adapter_version=? LIMIT 1",
        [TRIMMED_SINCE - 1],
    )?;
    let Some((publication,)) = untrimmed else {
        return Ok(false);
    };
    db.transaction(|| {
        for (table, unread) in UNREAD {
            if delete_some(db, table, &publication, unread)? {
                return Ok(true);
            }
        }
        db.exec(
            "UPDATE route_publications SET adapter_version=? WHERE id=?",
            params![TRIMMED_SINCE, publication],
        )?;
        Ok(true)
    })
}

/// One small step of deleting what no reader sees, answering whether more may remain: of a
/// publication to trim (`trim_step`), or else of an inactive one, `selected` from step to step of a
/// scheduler batch. Every step checks its activity and job again, because another transition can
/// run between deletions. A publication a job is still staging is kept.
pub(crate) fn sweep_routes_step(
    store: &Store,
    id: &str,
    selected: &mut Option<String>,
) -> Result<bool> {
    let db = store.routes_db(id)?;
    if trim_step(&db)? {
        return Ok(true);
    }
    let running = store.active_job_ids(id, JOB_KIND)?;
    let retained = match selected.as_deref() {
        Some(publication) => db
            .one_as::<(String, String)>(
                "SELECT id,job_id FROM route_publications WHERE id=? AND active=0",
                [publication],
            )?
            .filter(|(_, job)| !running.contains(job))
            .map(|(publication, _)| publication),
        None => None,
    };
    let publication = match retained {
        Some(publication) => Some(publication),
        None => db
            .one_as::<(String,)>(
                "SELECT id FROM route_publications WHERE active=0 AND \
             job_id NOT IN (SELECT value FROM json_each(?)) ORDER BY collected_at,id LIMIT 1",
                [serde_json::to_string(&running)?],
            )?
            .map(|(publication,)| publication),
    };
    let Some(publication) = publication else {
        *selected = None;
        return Ok(false);
    };
    *selected = Some(publication.clone());
    let remaining = db.transaction(|| {
        for table in ROW_TABLES.iter().chain(&["route_raw"]) {
            if delete_some(&db, table, &publication, "1")? {
                return Ok(true);
            }
        }
        db.exec("DELETE FROM route_publications WHERE id=?", [&publication])?;
        Ok(false)
    })?;
    if !remaining {
        *selected = None;
    }
    Ok(true)
}
