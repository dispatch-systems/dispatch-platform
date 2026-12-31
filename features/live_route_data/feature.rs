//! Live Route Data: each DSP's routes read as often as it sets, on its days and inside its window,
//! kept separately from the Routes collector's historical reads.
mod api;
mod backend;

use dispatch_core::manifest::{Feature, Loads, feature, optional, page_source, perm, sub};

pub const FEATURE: Feature = Feature {
    place: 140,
    // It reads the DSP's route source, Cortex, which switches on with it.
    switch: optional("live_route_data", "Live Routes", &["routes"]),
    depends_on: &["routes", "cortex"],
    permissions: &[perm("live_route_data.manage", "Manage Live Routes", 140)],
    subfeatures: &[
        sub(backend::map::SWITCH, "Maps").permissions(&[perm(
            "live_route_data.view",
            "View Maps",
            141,
        )]),
        sub(backend::overlay::ADDRESSES, "Address data"),
    ],
    routes: api::routes::routes,
    env: &[&["HOUSE_NUMBERS_VERSION"]],
    page_sources: &[page_source(
        "live_route_data.tiles",
        Loads::Calls,
        "https://tiles.openfreemap.org",
    )],
    // When it reads, on its own page of Settings.
    settings: &[backend::settings::COLLECTION],
    live_readers: &[&backend::reader::READER],
    ..feature("live_route_data")
};

const PAGE: &str = FEATURE.switch.id;

/// Whether this feature's background reader still has authority to run.
pub(crate) fn enabled(db: &dispatch_core::db::Store, dsp: &str) -> dispatch_core::Result<bool> {
    db.feature_enabled(dsp, PAGE)
}

#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    use api::types::*;
    dispatch_core::typescript!(
        cfg,
        LiveRoutes,
        LiveOverview,
        LiveMapRoute,
        LiveMapStop,
        LiveIssueKind,
        LivePackageIssue,
        MapOverlay,
        LiveUpdates,
        LivePosition,
        LiveDriver,
        LiveRoutePace,
        LivePoint,
        LiveRouteDetail,
        LiveRoutePatch,
        LiveStop,
        LiveParcel,
        LiveStopSummary,
        LivePopupParcel,
        LiveStopPopup,
        LiveStopDetails,
        LiveParcelDetails,
    )
}
