//! Request paths, what a response must be, and the shared budget for a day's route reads.
use super::capture::{MAX_CAPTURE_BYTES, add_capture_bytes};
use dispatch_core::{Error, Result};
use serde::Deserialize;
use serde_json::Value;
use std::sync::atomic::{AtomicUsize, Ordering};

pub(super) const SUMMARIES: &str = "/operations/execution/api/summaries";
pub(super) const ROUTE_SUMMARIES: &str = "/operations/execution/api/route-summaries";
pub(super) const ITINERARY: &str = "/operations/execution/api/itineraries/";
pub(crate) const LOCATIONS: &str = "/operations/execution/api/transporters/locationUpdate";
pub(super) const TR_DETAILS: &str = "/operations/execution/api/tasks/trDetails";
/// Where the application's API action asks for itinerary `id`.
pub(crate) fn itinerary_path(id: &str) -> String {
    format!(
        "{ITINERARY}{}",
        url::form_urlencoded::byte_serialize(id.as_bytes()).collect::<String>()
    )
}
/// A list's text, as JSON holding its `entries`: anything else would list nothing, and leave the
/// day without a route.
pub(super) fn parsed(text: &str, entries: &str) -> Result<Value> {
    serde_json::from_str(text)
        .ok()
        .filter(|list: &Value| list[entries].is_array())
        .ok_or_else(|| Error::new("cortex_content_incomplete", 502))
}
/// Only the owner of an itinerary response, read without building the whole tree.
#[derive(Deserialize)]
struct Whose {
    #[serde(rename = "itineraryDetails")]
    details: WhoseDetails,
}
#[derive(Deserialize)]
struct WhoseDetails {
    #[serde(rename = "itineraryId")]
    itinerary: String,
    #[serde(rename = "transporterId")]
    transporter: String,
}
pub(super) fn owned_by(text: &str, id: &str, transporter: &str) -> bool {
    serde_json::from_str::<Whose>(text)
        .is_ok_and(|w| w.details.itinerary == id && w.details.transporter == transporter)
}

/// A read's requests share one exact byte reservation for the day's accepted
/// responses. A failed reservation leaves the total unchanged.
#[derive(Default)]
pub(super) struct CaptureBudget(AtomicUsize);
impl CaptureBudget {
    /// What the day may still hold.
    pub(super) fn remaining(&self) -> usize {
        MAX_CAPTURE_BYTES.saturating_sub(self.0.load(Ordering::SeqCst))
    }
    pub(super) fn add(&self, bytes: usize) -> Result<()> {
        self.0
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |total| {
                add_capture_bytes(total, bytes).ok()
            })
            .map(|_| ())
            .map_err(|_| Error::new("routes_source_too_large", 502))
    }
}
