//! Every feature in features/, written by `dispatchdev generate`: the registry's,
//! each while the app's Cargo feature of its name is on. The registry puts them in their
//! places.
use dispatch_core::manifest::Feature;

pub const FEATURES: &[&Feature] = &[
    #[cfg(feature = "automations")]
    &dispatch_automations::FEATURE.registered(None, "automations"),
    #[cfg(feature = "cjf87gqd_hr_line")]
    &dispatch_cjf87gqd_hr_line::FEATURE.registered(Some("cjf87gqd"), "cjf87gqd_hr_line"),
    #[cfg(feature = "cjf87gqd_legacy_tracker")]
    &dispatch_cjf87gqd_legacy_tracker::FEATURE
        .registered(Some("cjf87gqd"), "cjf87gqd_legacy_tracker"),
    #[cfg(feature = "communications")]
    &dispatch_communications::FEATURE.registered(None, "communications"),
    #[cfg(feature = "conduct")]
    &dispatch_conduct::FEATURE.registered(None, "conduct"),
    #[cfg(feature = "daily_performance")]
    &dispatch_daily_performance::FEATURE.registered(None, "daily_performance"),
    #[cfg(feature = "documents")]
    &dispatch_documents::FEATURE.registered(None, "documents"),
    #[cfg(feature = "driver_match")]
    &dispatch_driver_match::FEATURE.registered(None, "driver_match"),
    #[cfg(feature = "driver_profiles")]
    &dispatch_driver_profiles::FEATURE.registered(None, "driver_profiles"),
    #[cfg(feature = "dvic")]
    &dispatch_dvic::FEATURE.registered(None, "dvic"),
    #[cfg(feature = "games")]
    &dispatch_games::FEATURE.registered(None, "games"),
    #[cfg(feature = "home")]
    &dispatch_home::FEATURE.registered(None, "home"),
    #[cfg(feature = "live_route_data")]
    &dispatch_live_route_data::FEATURE.registered(None, "live_route_data"),
    #[cfg(feature = "routes")]
    &dispatch_routes::FEATURE.registered(None, "routes"),
    #[cfg(feature = "settings")]
    &dispatch_settings::FEATURE.registered(None, "settings"),
    #[cfg(feature = "shifts")]
    &dispatch_shifts::FEATURE.registered(None, "shifts"),
    #[cfg(feature = "slack")]
    &dispatch_slack::FEATURE.registered(None, "slack"),
    #[cfg(feature = "team")]
    &dispatch_team::FEATURE.registered(None, "team"),
    #[cfg(feature = "timecard")]
    &dispatch_timecard::FEATURE.registered(None, "timecard"),
    #[cfg(feature = "uniforms")]
    &dispatch_uniforms::FEATURE.registered(None, "uniforms"),
    #[cfg(feature = "vans")]
    &dispatch_vans::FEATURE.registered(None, "vans"),
    #[cfg(feature = "weekly_scorecard")]
    &dispatch_weekly_scorecard::FEATURE.registered(None, "weekly_scorecard"),
];

/// Every feature's API types in TypeScript, as each lists them, for the app's export test.
#[cfg(test)]
// A build with no feature has none to ask, and uses neither.
#[allow(unused_variables)]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    #[allow(unused_mut)]
    let mut all = dispatch_core::Typescript::new();
    #[cfg(feature = "automations")]
    all.extend(dispatch_automations::typescript(cfg));
    #[cfg(feature = "cjf87gqd_legacy_tracker")]
    all.extend(dispatch_cjf87gqd_legacy_tracker::typescript(cfg));
    #[cfg(feature = "communications")]
    all.extend(dispatch_communications::typescript(cfg));
    #[cfg(feature = "conduct")]
    all.extend(dispatch_conduct::typescript(cfg));
    #[cfg(feature = "daily_performance")]
    all.extend(dispatch_daily_performance::typescript(cfg));
    #[cfg(feature = "documents")]
    all.extend(dispatch_documents::typescript(cfg));
    #[cfg(feature = "driver_match")]
    all.extend(dispatch_driver_match::typescript(cfg));
    #[cfg(feature = "dvic")]
    all.extend(dispatch_dvic::typescript(cfg));
    #[cfg(feature = "games")]
    all.extend(dispatch_games::typescript(cfg));
    #[cfg(feature = "home")]
    all.extend(dispatch_home::typescript(cfg));
    #[cfg(feature = "live_route_data")]
    all.extend(dispatch_live_route_data::typescript(cfg));
    #[cfg(feature = "routes")]
    all.extend(dispatch_routes::typescript(cfg));
    #[cfg(feature = "slack")]
    all.extend(dispatch_slack::typescript(cfg));
    #[cfg(feature = "timecard")]
    all.extend(dispatch_timecard::typescript(cfg));
    #[cfg(feature = "uniforms")]
    all.extend(dispatch_uniforms::typescript(cfg));
    #[cfg(feature = "weekly_scorecard")]
    all.extend(dispatch_weekly_scorecard::typescript(cfg));
    all
}
