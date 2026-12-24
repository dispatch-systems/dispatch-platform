//! Cortex performance API transport, and the rules for what it answers, shared by daily
//! performance and weekly scorecards.
mod fetch;
mod shrunk;
mod types;
mod values;

pub(crate) use fetch::{Api, Found, mismatched};
pub use shrunk::{StoredRead, confirmed, shrunk};
pub(crate) use types::names_only;
pub use types::{Dataset, DatasetCapture, MAX_ROWS, Read, TimeFrame};
pub use values::{number, text};
