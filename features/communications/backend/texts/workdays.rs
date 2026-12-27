//! Each day a driver texted on a work phone, for the line that begins it in their work
//! conversation: the route and van they drove, today's as live route data holds it, an earlier
//! day's as Routes kept it (`driver_routes`), with what the DSP calls the van (`amazon_fleet`).
use super::{live_day, model::Text, zone};
use crate::{api::types::Workday, backend::today};
use dispatch_core::{Result, db::Store, foundation::clock};
use dispatch_routes_contract::{self as routes, MOST_DAYS, RouteDay};
use jiff::{civil::Date, tz::TimeZone};
use std::collections::BTreeSet;

/// The days `texts` were written on, each with the route and van the driver `id` of the source
/// `source` drove that day, as far as Routes knows.
pub fn of(
    db: &Store,
    dsp: &str,
    source: &str,
    id: &str,
    texts: &[Text],
    known: Option<&TimeZone>,
) -> Result<Vec<Workday>> {
    let zone = match known {
        Some(zone) => zone.clone(),
        None => zone(db, dsp)?,
    };
    let days: BTreeSet<Date> = texts
        .iter()
        .map(|text| clock::day(&zone, text.at))
        .collect();
    if days.is_empty() {
        return Ok(Vec::new());
    }
    let ids = [id.to_owned()];
    let mut driven: Vec<RouteDay> = Vec::new();
    // A stopped day's last live read still has the route, even without a collection.
    let live =
        live_day::last_read(db, dsp)?.filter(|(reader, _)| reader.source().as_str() == source);
    if let Some((reader, held)) = &live {
        driven.extend(reader.routes(db, dsp, &ids, &held.day)?.routes);
    }
    if let Some(reader) =
        routes::for_dsp(db, dsp)?.filter(|reader| reader.source().as_str() == source)
    {
        for (from, to) in reaches(&days) {
            // For the live day alone the filter below would discard every saved route.
            let first = from.to_string();
            if from == to && live.as_ref().is_some_and(|(_, held)| held.day == first) {
                continue;
            }
            let kept = reader.itineraries(db, dsp, &ids, &first, &to.to_string())?;
            driven.extend(
                kept.into_iter()
                    .filter(|route| live.as_ref().is_none_or(|(_, held)| route.day != held.day)),
            );
        }
    }
    // Only the days written on are shown, and their vans named.
    let shown: BTreeSet<String> = days.iter().map(Date::to_string).collect();
    driven.retain(|route| shown.contains(&route.day));
    let mut busiest = today::busiest(driven, |route| route.day.clone());
    let vans = today::vans(
        db,
        dsp,
        busiest.values().filter_map(|route| route.vin.as_ref()),
    )?;
    Ok(shown
        .into_iter()
        .map(|day| {
            let route = busiest.remove(&day);
            let shown = today::shown(route.as_ref(), &vans, None);
            Workday {
                day,
                route: shown.route,
                van: shown.van,
            }
        })
        .collect())
}

/// The reads of Routes that reach every one of `days`, in order: each from a day to the last
/// within its reach.
fn reaches(days: &BTreeSet<Date>) -> Vec<(Date, Date)> {
    let mut reaches: Vec<(Date, Date)> = Vec::new();
    for &day in days {
        match reaches.last_mut() {
            Some((from, to)) if i64::from((day - *from).get_days()) < MOST_DAYS => *to = day,
            _ => reaches.push((day, day)),
        }
    }
    reaches
}

#[cfg(test)]
#[path = "../../tests/backend/texts/workdays.rs"]
mod tests;
