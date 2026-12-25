//! A day's responses from Amazon, stored whole and compressed beside its rows (`route_raw`): its
//! two lists, and each itinerary's own. One itinerary's view, a rebuild of the day's rows, and the
//! work phones of a day saved before Routes kept them are read from them. A day may be without
//! them, all together: the next release lets go of those of a day more than 90 days old, whose rows
//! stay.
use dispatch_core::{
    Error, Result,
    db::{Db, millis, s},
};
use dispatch_cortex::{
    discovery::Scope,
    routes::{Capture, Collection, Compressed, Encoding, ItineraryCapture, Lists, Mode, listed},
};
use rusqlite::params;
use serde_json::Value;

/// That a row of `route_publications` still has its responses, in SQL.
pub(super) const HELD: &str =
    "EXISTS (SELECT 1 FROM route_raw WHERE publication_id=route_publications.id)";
/// What the two lists are stored by.
const SUMMARIES: &str = "summaries";
const ROUTE_SUMMARIES: &str = "route_summaries";
/// What an itinerary's response is stored by.
pub(super) fn itinerary_name(id: &str) -> String {
    format!("itinerary:{id}")
}

/// A day's two lists and what each is stored by, compressed ahead of the database turn that
/// stores them.
pub(super) fn lists(lists: &Lists) -> Result<[(&'static str, Compressed); 2]> {
    let compressed = |list: &Value| Compressed::of_text(&serde_json::to_string(list)?);
    Ok([
        (SUMMARIES, compressed(&lists.summaries)?),
        (ROUTE_SUMMARIES, compressed(&lists.route_summaries)?),
    ])
}
/// Stores one of `publication`'s responses by `name`, inside the caller's transaction.
pub(super) fn write(db: &Db, publication: &str, name: &str, response: &Compressed) -> Result<()> {
    db.0.prepare_cached(
        "INSERT INTO route_raw(publication_id,name,encoding,raw_bytes,body) VALUES (?,?,?,?,?)",
    )?
    .execute(params![
        publication,
        name,
        response.encoding,
        response.bytes as i64,
        response.body
    ])?;
    Ok(())
}
/// Leaves `publication`, a live day, two empty lists in place of what the release before kept of it.
/// Gone back to, that release saves a live day from its lists as its reading stops. With none the
/// stop would fail each minute, and no other day be read; from its own it would save the day as it
/// was before this release read on. Empty ones it refuses for good (`routes_capture_invalid`), and
/// the day stops.
pub(super) fn leave_empty_lists(db: &Db, publication: &str) -> Result<()> {
    db.exec(
        "DELETE FROM route_raw WHERE publication_id=?",
        [publication],
    )?;
    let empty = Compressed::of_text("{}")?;
    write(db, publication, SUMMARIES, &empty)?;
    write(db, publication, ROUTE_SUMMARIES, &empty)
}
/// The response of `publication` stored by `name`, or none, as on a day without its responses.
pub(super) fn read(db: &Db, publication: &str, name: &str) -> Result<Option<Compressed>> {
    let row = db.one_as::<(Encoding, i64, Vec<u8>)>(
        "SELECT encoding,raw_bytes,body FROM route_raw WHERE publication_id=? AND name=?",
        [publication, name],
    )?;
    row.map(|(encoding, bytes, body)| {
        Ok(Compressed {
            encoding,
            body,
            bytes: usize::try_from(bytes).map_err(|_| Error::new("routes_capture_invalid", 502))?,
        })
    })
    .transpose()
}
/// `publication`'s day as it was collected, from its responses, each itinerary's still compressed:
/// refused when it lacks one (`routes_capture_invalid`).
pub(super) fn capture(db: &Db, publication: &str) -> Result<Capture> {
    let day = db
        .one("SELECT * FROM route_publications WHERE id=?", [publication])?
        .ok_or_else(|| Error::new("not_found", 404))?;
    let response = |name: &str| {
        read(db, publication, name)?.ok_or_else(|| Error::new("routes_capture_invalid", 502))
    };
    let list =
        |name: &str| -> Result<Value> { Ok(serde_json::from_str(&response(name)?.text()?)?) };
    let scope = Scope {
        date: s(&day, "day").into(),
        station: s(&day, "station").into(),
        service_area_id: s(&day, "service_area_id").into(),
        provider: s(&day, "provider").into(),
        timezone: s(&day, "timezone").into(),
    };
    let (summaries, route_summaries) = (list(SUMMARIES)?, list(ROUTE_SUMMARIES)?);
    let itineraries = (listed(&summaries, &scope).into_iter())
        .map(|(id, transporter_id)| {
            Ok(ItineraryCapture {
                detail: response(&itinerary_name(&id))?,
                id,
                transporter_id,
            })
        })
        .collect::<Result<_>>()?;
    let at = |key: &str| millis(s(&day, key)).unwrap_or(0);
    Ok(Capture {
        version: 1,
        collection: Collection::Routes,
        mode: Mode::parse(s(&day, "mode")).unwrap_or_default(),
        lists: Lists {
            scope,
            started_at: at("started_at"),
            finished_at: at("collected_at"),
            summaries,
            route_summaries,
        },
        itineraries,
    })
}
