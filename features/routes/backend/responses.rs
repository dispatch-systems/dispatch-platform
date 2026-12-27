//! A day's responses from Amazon, without driver telemetry, compressed beside its rows (`route_raw`): its
//! two lists, and each itinerary's own. One itinerary's view, a rebuild of the day's rows, and the
//! work phones of a day saved before Routes kept them are read from them. A day's are let go
//! together, `KEPT_DAYS` after it, while its rows stay as long as the DSP keeps the day.
use dispatch_core::{
    Error, Result,
    db::{Db, millis, s},
};
use dispatch_cortex::{
    discovery::Scope,
    routes::{Capture, Collection, Compressed, Encoding, ItineraryCapture, Lists, Mode, listed},
};
use jiff::{ToSpan, civil::Date};
use rusqlite::params;
use serde_json::Value;

/// How many days a day's responses are kept.
const KEPT_DAYS: i64 = 90;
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

/// Only driver telemetry is excluded. Stop and package event locations remain evidence.
pub(super) fn remove_positions(people: &mut Value) -> bool {
    let mut changed = false;
    for person in people.as_array_mut().into_iter().flatten() {
        if let Some(point) = person.get_mut("lastLocation")
            && !point.is_null()
        {
            *point = Value::Null;
            changed = true;
        }
    }
    changed
}

/// Keep all unknown itinerary fields and avoid building a JSON tree of stops and packages.
pub(super) fn archive(mut text: String, original: Compressed) -> Result<Compressed> {
    #[derive(serde::Deserialize)]
    struct Envelope<'a> {
        #[serde(borrow)]
        transporters: Option<&'a serde_json::value::RawValue>,
    }
    let envelope: Envelope<'_> = serde_json::from_str(&text)?;
    if let Some(raw) = envelope.transporters {
        let raw = raw.get();
        let mut people: Value = serde_json::from_str(raw)?;
        if remove_positions(&mut people) {
            let start = raw.as_ptr() as usize - text.as_ptr() as usize;
            text.replace_range(start..start + raw.len(), &serde_json::to_string(&people)?);
            return Compressed::of_text(&text);
        }
    }
    match original.encoding {
        Encoding::Zstd => Ok(original),
        Encoding::Gzip => Compressed::of_text(&text),
    }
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
/// The response of `publication` stored by `name`, or none, as once the day's are let go.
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
/// Lets go of the responses of the oldest day that has them, once it's more than `KEPT_DAYS`
/// before `today`: one day's at a time, as they are some megabytes. Work phones not extracted from
/// them by then never can be (`phone_backfill`).
pub(super) fn expire(db: &Db, today: Date) -> Result<()> {
    db.exec(
        &format!(
            "DELETE FROM route_raw WHERE publication_id=(SELECT id FROM route_publications \
             WHERE active=1 AND day<? AND {HELD} ORDER BY day LIMIT 1)"
        ),
        [(today - KEPT_DAYS.days()).to_string()],
    )?;
    Ok(())
}
