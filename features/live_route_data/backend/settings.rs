//! Live Route Data's settings, on its own page of a DSP's Settings, which draws them from this
//! declaration alone.
use dispatch_core::{
    Error, Result,
    db::Store,
    ensure,
    manifest::{Days, Schedule, Section, choice, days, section, time, toggle},
};
use serde::Deserialize;
use serde_json::Value;
use std::time::Duration;

/// When Live Route Data reads a DSP's routes, where the DSP is: on which days, from when until
/// when, and how often; and whether the day is collected into historical route data as it stops,
/// for those holding `live_route_data.manage`, who see how its reads go with it. Its id and its
/// fields' are permanent once shipped: each DSP's values are kept under them.
pub const COLLECTION: Section = section(
    "live_route_data.collection",
    "Collection",
    "live_route_data.manage",
    &[
        days("days", "Days", Days::ALL),
        time("start", "Start", "08:00"),
        time("stop", "Stop", "21:00"),
        choice("every", "Every", EVERY, "1"),
        toggle("save_to_history", "Save to historical route data", true),
    ],
)
.reader(super::reader::ID)
.saved(checked);

/// How often it may read, in minutes, each with its label.
const EVERY: &[(&str, &str)] = &[
    ("0.5", "30 sec"),
    ("1", "1 min"),
    ("2", "2 min"),
    ("5", "5 min"),
];

/// `COLLECTION`'s values, each field by its id: its default until the DSP saves one.
#[derive(Deserialize)]
pub struct Collection {
    pub days: Days,
    pub start: String,
    pub stop: String,
    /// How often it reads, in minutes: one of `EVERY`'s.
    pub every: String,
    /// Whether the day is collected into historical route data as it stops.
    pub save_to_history: bool,
}
impl Collection {
    /// When the DSP's routes are read, as the live readers keep it.
    pub fn schedule(&self) -> Result<Schedule> {
        let minutes: f64 = (self.every.parse()).map_err(|_| Error::new("invalid_input", 400))?;
        let every = Duration::from_secs((minutes * 60.0) as u64);
        Schedule::new(self.days, &self.start, &self.stop, every)
    }
}

/// The DSP's `COLLECTION`, as Live Route Data reads it: one keyed lookup, of the DSP the caller
/// was authorized for.
pub(crate) fn collection(db: &Store, dsp: &str) -> Result<Collection> {
    dispatch_core::settings::read(db, dsp, &COLLECTION)
}

/// Refuses, in the save's own write, a schedule on no day (`live_route_data_days_required`),
/// and a window whose stop is no later than its start (`live_route_data_window_invalid`): a live
/// day is one calendar day where the DSP is, so its window never runs past midnight, and every
/// read of it is a read of today.
fn checked(_: &Store, _: &str, values: &Value) -> Result<()> {
    let collection = Collection::deserialize(values)?;
    ensure(
        !collection.days.is_empty(),
        "live_route_data_days_required",
        400,
    )?;
    let schedule = collection.schedule()?;
    ensure(
        schedule.stop() > schedule.start(),
        "live_route_data_window_invalid",
        400,
    )
}

#[cfg(test)]
#[path = "../tests/backend/settings.rs"]
mod tests;
