//! Live Route Data: each DSP's routes read every few minutes on the days and inside the window it
//! sets, kept as today's live route data, and collected into historical route data as the window
//! ends if it chooses. Its README says more.
mod backend;

use dispatch_core::manifest::{Feature, feature, optional, perm};

pub const FEATURE: Feature = Feature {
    place: 140,
    // It reads the DSP's route source, Cortex, which switches on with it.
    switch: optional("live_route_data", "Live Route Data", &["routes"]),
    depends_on: &["routes", "cortex"],
    permissions: &[perm(
        "live_route_data.manage",
        "Manage Live Route Data",
        140,
    )],
    // When it reads, on its own page of Settings.
    settings: &[backend::settings::COLLECTION],
    live_readers: &[&backend::reader::READER],
    ..feature("live_route_data")
};

/// Whether this feature's background reader still has authority to run.
pub(crate) fn enabled(db: &dispatch_core::db::Store, dsp: &str) -> dispatch_core::Result<bool> {
    db.feature_enabled(dsp, FEATURE.switch.id)
}
