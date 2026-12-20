//! Games's logic. It is private to the crate: `feature.rs` re-exports what the app or a
//! declared dependant uses.
//!
//! A game is a frame (`dispatch_core::server::http::Frame`): a page of its own, drawn by its
//! folder in `frontend/frames/`, that the Games page shows. `GAMES` lists them, and the
//! library shows them in its order. A game that needs the server has a module here and routes
//! under `/api/dsp/games/<its address>/`, which its page reaches through the Games page.
pub(crate) mod wordy;

use crate::api::types::Introduced;
use dispatch_core::{
    Result,
    foundation::validate as v,
    manifest::{Preference, PreferenceValue, preference},
    server::{cache::DataDomain, http::Frame},
};

/// What a game's write changes: its own play, which no cached read of another owner shows.
pub const DOMAIN: DataDomain = DataDomain::new("games");

/// The games each member has been shown how to play.
pub const INTRODUCED: Preference = preference::<Introduced>("games.introduced");

/// The most games it names, far past what the library has.
const MOST: usize = 200;
impl PreferenceValue for Introduced {
    fn check(&self) -> Result<()> {
        v::ids(&self.games, MOST)
    }
}

/// Every game, in the library's order.
pub const GAMES: &[Frame] = &[wordy::GAME];
