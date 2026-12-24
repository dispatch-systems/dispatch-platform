//! What Cortex reads, one module per kind of data, each kept by one feature.
pub mod associates;
pub mod daily_performance;
pub mod dvic;
pub mod meals;
pub mod routes;
pub mod shifts;
pub mod vans;
pub(crate) mod verification;
pub mod weekly_scorecard;

/// Extra synthetic people for a large local schedule preview. Keep the same transporter
/// IDs across both fixture collections, including when Run now reads shifts again.
fn extra_drivers() -> Vec<(String, String)> {
    std::env::var("DISPATCH_FIXTURE_EXTRA_DRIVERS")
        .unwrap_or_default()
        .lines()
        .take(80)
        .enumerate()
        .map(|(i, name)| (format!("preview-{i}"), name.to_owned()))
        .collect()
}

#[cfg(test)]
#[path = "../tests/backend/collections/requests.rs"]
mod tests;
