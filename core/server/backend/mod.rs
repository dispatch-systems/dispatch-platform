//! The server: HTTP, `State`, admission, the response cache, live updates, presence, operations
//! and mail.
pub mod admission;
#[path = "../api/mod.rs"]
pub mod api;
pub mod cache;
pub mod faults;
pub mod http;
pub mod live;
pub mod mail;
pub mod operations;
pub mod presence;
pub mod startup;
pub(crate) mod state;
