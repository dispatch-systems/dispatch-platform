//! The read-cache domain Slack's data, the texts' and the phones' are all in.
use dispatch_core::server::cache::DataDomain;

/// What Communications' writes change, for the read cache: its own data alone.
pub const DOMAIN: DataDomain = DataDomain::new("communications");
