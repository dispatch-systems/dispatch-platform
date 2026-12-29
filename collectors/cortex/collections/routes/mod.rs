//! Routes: a station's day of itineraries, as the execution pages read them.
mod browser;
mod capture;
pub(crate) mod collect;
mod native;
mod outline;
pub(crate) mod page;
pub(crate) mod protocol;
mod signed;
mod traffic;
pub use traffic::Traffic;

pub use crate::connection::gate::{Authority, pace};
pub use browser::Browser;
pub use capture::{
    Capture, Collection, Compressed, Encoding, ItineraryCapture, JOB_KIND, Lists, MAX_BODY,
    MAX_CAPTURE_BYTES, MAX_ITINERARIES, Mode, Request, fixture, listed, token,
};
pub use native::{Failure, Native, TaskDetail, TaskDetailQuery, Wanted};
use serde::{Deserialize, Serialize};

/// How a day's itineraries are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Navigation {
    /// The list's application signs every read, which is downloaded; what that does not
    /// read is read by moving the application between itineraries.
    Signed,
    /// Every read is signed here, with no page; a day that does not read whole is read as
    /// `Signed` reads it.
    Native,
}
/// How a day is read. Native reads avoid browser signing and rendering, with bounded
/// downloads. Compare the alternatives with the `measure_route_method` operator probe.
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub(crate) struct Method {
    pub navigation: Navigation,
    /// Tabs reading itineraries at once.
    pub tabs: usize,
    /// Reads the application signs downloaded at once.
    pub downloads: usize,
}
impl Default for Method {
    fn default() -> Self {
        Self {
            navigation: Navigation::Native,
            tabs: 3,
            downloads: 4,
        }
    }
}

/// What a job's metrics call a day read natively.
pub const NATIVE: &str = "routes_native";
