//! Automations's logic. It is private to the crate: `feature.rs` re-exports what the app or a
//! declared dependant uses.
use dispatch_core::server::cache::DataDomain;

pub(crate) mod audience;
pub(crate) mod reading;
pub(crate) mod runs;
pub(crate) mod storage;
pub(crate) mod templates;

#[cfg(test)]
#[path = "../tests/backend/support.rs"]
pub(crate) mod support;

/// What its writes change: a DSP's automations and their runs.
pub const DOMAIN: DataDomain = DataDomain::new("automations");
