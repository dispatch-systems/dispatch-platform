//! Today's Routes, while live route data holds today: each driver its routes name, with their
//! route as last read live and the work phone they have now, and their work conversation; each
//! driver gone from the day's list, once their conversation was written in today; and each work
//! phone nobody had that texted today, as itself. At the stop it's empty, and the conversations
//! stay. Offered while the DSP has live route data.
use super::{
    live_day::LiveDay, model::TextConversation, numbers::Numbers, reading, storage::TextStore,
};
use crate::{
    api::types::{RouteDriver, TodaysRoutes},
    backend::{changes::ChangeStore, people::People, today},
};
use dispatch_core::{Result, State, db::Store, foundation::names};
use dispatch_routes_contract as routes;
use std::collections::{BTreeMap, HashMap};

/// Whether the DSP has Today's Routes: it has live route data.
pub fn offered(db: &Store, dsp: &str) -> Result<bool> {
    Ok(routes::live_for_dsp(db, dsp)?.is_some())
}

/// Today's Routes as it is now: its drivers by name, and the work phones nobody had, the latest
/// written in first.
pub fn read(db: &Store, state: &State, dsp: &str) -> Result<TodaysRoutes> {
    // Before anything it answers for.
    let revision = db.communications_revision(dsp, None)?;
    let Some(live) = LiveDay::read(db, dsp)? else {
        return Ok(TodaysRoutes {
            revision,
            day: None,
            drivers: Vec::new(),
            phones: Vec::new(),
        });
    };
    let routes = today::busiest(live.reader.day(db, dsp)?.routes, today::driver);
    let phones_now = live.phones(db, dsp)?;
    let vans = today::vans(
        db,
        dsp,
        routes.values().filter_map(|route| route.vin.as_ref()),
    )?;
    // Their work conversations, and every one written in today: those of drivers gone from the
    // day's list, and of work phones nobody had.
    let ids: Vec<String> = routes.keys().cloned().collect();
    let mut kept: BTreeMap<String, TextConversation> = BTreeMap::new();
    for conversation in db
        .communications_drivers(dsp, &live.source, &ids)?
        .into_iter()
        .chain(db.communications_work_from(dsp, live.from)?)
    {
        let ours = conversation
            .driver
            .as_ref()
            .is_none_or(|(source, _)| *source == live.source);
        if ours {
            kept.insert(conversation.id.clone(), conversation);
        }
    }
    let people = People::read(db, state, dsp)?;
    let conversations = if kept.is_empty() {
        Vec::new()
    } else {
        let numbers = Numbers::read(db, dsp, None)?;
        reading::conversations(db, &people, &numbers, dsp, kept.into_values().collect())?
    };
    let (mut theirs, mut phones) = (HashMap::new(), Vec::new());
    for conversation in conversations {
        match conversation.driver_id.clone() {
            Some(driver) => {
                theirs.insert(driver, conversation);
            }
            None => phones.push(conversation),
        }
    }
    let gone: Vec<String> = theirs
        .keys()
        .filter(|driver| !routes.contains_key(*driver))
        .cloned()
        .collect();
    let mut drivers: Vec<RouteDriver> = routes
        .keys()
        .chain(&gone)
        .map(|driver| RouteDriver {
            driver_id: driver.clone(),
            person: people.routed(live.reader.source(), driver),
            today: today::shown(
                routes.get(driver),
                &vans,
                phones_now.get(driver).map(String::as_str),
            ),
            routed: routes.contains_key(driver),
            conversation: theirs.remove(driver),
        })
        .collect();
    drivers.sort_by(|a, b| names::compare(&a.person.name, &b.person.name));
    phones.sort_by(|a, b| b.last_at.cmp(&a.last_at).then_with(|| b.id.cmp(&a.id)));
    Ok(TodaysRoutes {
        revision,
        day: Some(live.day),
        drivers,
        phones,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/texts/todays_routes.rs"]
mod tests;
