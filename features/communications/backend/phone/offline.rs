//! Dispatch Phone's own phones no one heard from for long, among what platform owners are told is
//! broken: only of the day where the DSP is, as a phone may well be put away or off at night.
use super::storage::DeviceStore;
use dispatch_core::{
    Result, accounts::api::types::Dsp, db::Store, foundation::clock, manifest::Trouble,
};
use std::ops::Range;

/// How long of the day a phone isn't heard from before it's a trouble.
const OFFLINE_MS: i64 = 30 * 60 * 1000;
/// The hours of the day: from 7 AM until 9 PM.
const DAY: Range<i8> = 7..21;

/// Each phone an app holds that's offline: by its name while there are several.
pub fn offline(db: &Store, dsp: &Dsp, now: i64) -> Result<Vec<Trouble>> {
    let zone = clock::zone(&dsp.timezone)?;
    let local = clock::local(&zone, now);
    let morning = clock::instant(&zone, local.date().at(DAY.start, 0, 0, 0));
    let Some(morning) = morning.filter(|_| DAY.contains(&local.hour())) else {
        return Ok(Vec::new());
    };
    let mut phones = db.phones_devices(&dsp.id, None)?;
    phones.retain(|phone| !phone.stand_in);
    let several = phones.len() > 1;
    let gone = |at: i64| now - at.max(morning) >= OFFLINE_MS;
    Ok(phones
        .into_iter()
        .filter(|phone| phone.last_seen_at.is_some_and(gone))
        .map(|phone| Trouble {
            words: match several {
                true => format!("{} offline", phone.name),
                false => "Dispatch Phone offline".into(),
            },
            id: phone.id,
        })
        .collect())
}

#[cfg(test)]
#[path = "../../tests/backend/phone/offline.rs"]
mod tests;
