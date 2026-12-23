//! Games's logic. It is private to the crate: `feature.rs` re-exports what the app or a
//! declared dependant uses.
//!
//! A game is a frame (`dispatch_core::server::http::Frame`): a page of its own, drawn by its
//! folder in `frontend/frames/`, that the Games page shows. `GAMES` lists them, and the
//! library shows them in its order, the daily ones apart. A game says all there is about it in
//! its own module here, so nothing its games share names one of them. One that needs the server
//! has routes under `/api/dsp/games/<its address>/`, which its page reaches through the Games
//! page.
pub(crate) mod categories;
pub(crate) mod daily;
pub(crate) mod demo;
pub(crate) mod hub;
pub(crate) mod huey;
pub(crate) mod introduced;
pub(crate) mod pin_city;
pub(crate) mod slice;
pub(crate) mod vault;
pub(crate) mod wordy;

use daily::Daily;
use dispatch_core::server::{cache::DataDomain, http::Frame};
use std::sync::LazyLock;

/// What a game's write changes: its own play, which no cached read of another owner shows.
pub const DOMAIN: DataDomain = DataDomain::new("games");

/// A game in the library.
pub(crate) struct Game {
    pub page: Frame,
    /// What a daily game shares with the others. None for one played at any time.
    pub daily: Option<&'static Daily>,
}

/// Every game, in the library's order.
pub(crate) static GAMES: &[&Game] = &[
    &wordy::GAME,
    &huey::GAME,
    &vault::GAME,
    &categories::GAME,
    &slice::GAME,
    &pin_city::GAME,
];

/// What the daily games among them share.
pub(crate) fn dailies() -> impl Iterator<Item = &'static Daily> {
    GAMES.iter().filter_map(|game| game.daily)
}

/// Every game's page.
pub(crate) static PAGES: LazyLock<Vec<Frame>> =
    LazyLock::new(|| GAMES.iter().map(|game| game.page).collect());

/// Deletes a DSP's game history, and has the hub told that the DSP is gone.
pub(crate) fn forget_dsp(store: &dispatch_core::db::Store, dsp: &str) -> dispatch_core::Result<()> {
    hub::storage::forget_dsp(store, dsp)?;
    daily::forget_dsp(store, dsp)
}

/// Remove the DSP-local guide record, the platform-wide game history and the hub's record.
pub(crate) fn forget_member(
    store: &dispatch_core::db::Store,
    dsp: &str,
    user: &str,
) -> dispatch_core::Result<()> {
    introduced::forget_member(store, dsp, user)?;
    hub::storage::forget_member(store, dsp, user)?;
    daily::forget_member(store, dsp, user)
}

#[cfg(test)]
#[path = "../tests/backend/fixture.rs"]
mod fixture;
