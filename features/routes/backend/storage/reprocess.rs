//! Whole-day rebuilding from stored responses, preserving kept phones and changed-day notes.
use super::{
    ROW_TABLES, RoutesStore,
    reads::{PUBLICATION_SELECT, publication},
};
use crate::{
    api::types::RouteReprocess,
    backend::{
        changed,
        maintenance::TRIMMED_SINCE,
        publishing::{Writes, planned_routes, share, stage_itinerary, write_routes},
        responses,
        shaping::prepare,
        work_phones,
    },
};
use dispatch_core::{
    Error, Result,
    db::{Store, s},
};
use rusqlite::params;

/// Rebuilds every active publication's rows, or one day's, from the responses it stored: what a
/// release that reads more of them needs, without collecting again. One without them is left as it
/// is. An itinerary its responses show no work phone for keeps the one its rows rebuilt stored
/// (`work_phones`). A day an earlier release saved is left for the upkeep to trim of the rows only that
/// release read (`maintenance::trim_step`). Each day rebuilt is noted, to tell of (`changed`).
pub(super) fn reprocess_routes(
    store: &Store,
    id: &str,
    day: Option<&str>,
) -> Result<RouteReprocess> {
    if let Some(day) = day {
        dispatch_core::foundation::validate::date(day)?;
    }
    let db = store.routes_db(id)?;
    let publications = db.all(
        &format!(
            "SELECT id,day FROM route_publications WHERE active=1 AND (?1 IS NULL OR day=?1) \
             AND {} ORDER BY day",
            responses::HELD
        ),
        [day],
    )?;
    let mut rebuilt = Vec::new();
    for row in &publications {
        let publication = s(row, "id").to_owned();
        let capture = responses::capture(&db, &publication)?;
        let prepared = prepare(&capture)?;
        let routes = planned_routes(&capture.lists);
        db.transaction(|| {
            let phones = work_phones::Stored::of(&db, &publication)?;
            // Rebuild shared staging from this capture too: keys omitted by the current
            // shaper must not replay an earlier staged identity over a later day's. Keep
            // this reset and the final share inside the same day transaction.
            for table in ROW_TABLES {
                db.exec(
                    &format!("DELETE FROM {table} WHERE publication_id=?"),
                    [&publication],
                )?;
            }
            let day = s(row, "day");
            write_routes(&db, Writes::Staged, &publication, day, routes)?;
            for itinerary in &prepared {
                stage_itinerary(&db, &publication, day, itinerary)?;
            }
            phones.keep_staged(&db, &publication)?;
            share(&db, &publication, day)?;
            db.exec(
                "UPDATE route_publications SET route_count=?,itinerary_count=?,stop_count=?,task_count=?,\
                 adapter_version=max(adapter_version,?) WHERE id=?",
                params![
                    routes.len() as i64,
                    prepared.len() as i64,
                    prepared.iter().map(|i| i.stops.len()).sum::<usize>() as i64,
                    prepared.iter().map(|i| i.tasks.len()).sum::<usize>() as i64,
                    TRIMMED_SINCE - 1,
                    publication
                ],
            )?;
            changed::note(&db, day)?;
            Ok(())
        })?;
        let fresh = db
            .one(&format!("{PUBLICATION_SELECT} WHERE id=?"), [&publication])?
            .ok_or_else(|| Error::new("not_found", 404))?;
        rebuilt.push(self::publication(&fresh));
    }
    Ok(RouteReprocess {
        publications: rebuilt,
    })
}
