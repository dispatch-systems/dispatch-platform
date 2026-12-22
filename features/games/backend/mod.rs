//! Games's logic. It is private to the crate: `feature.rs` re-exports what the app or a
//! declared dependant uses.
//!
//! A game is a frame (`dispatch_core::server::http::Frame`): a page of its own, drawn by its
//! folder in `frontend/frames/`, that the Games page shows. `GAMES` lists them, and the
//! library shows them in its order. A game that needs the server has a module here and routes
//! under `/api/dsp/games/<its address>/`, which its page reaches through the Games page.
pub(crate) mod categories;
pub(crate) mod daily;
pub(crate) mod demo;
pub(crate) mod huey;
pub(crate) mod introduced;
pub(crate) mod pin_city;
pub(crate) mod slice;
pub(crate) mod vault;
pub(crate) mod wordy;

use dispatch_core::server::{cache::DataDomain, http::Frame};

/// What a game's write changes: its own play, which no cached read of another owner shows.
pub const DOMAIN: DataDomain = DataDomain::new("games");

/// Every game, in the library's order.
pub const GAMES: &[Frame] = &[
    wordy::GAME,
    huey::GAME,
    vault::GAME,
    categories::GAME,
    slice::GAME,
    pin_city::GAME,
];

/// Remove both the DSP-local guide record and the platform-wide game history.
pub(crate) fn forget_member(
    store: &dispatch_core::db::Store,
    dsp: &str,
    user: &str,
) -> dispatch_core::Result<()> {
    introduced::forget_member(store, dsp, user)?;
    daily::forget_member(store, dsp, user)
}

#[cfg(test)]
#[path = "../tests/backend/fixture.rs"]
mod fixture;
