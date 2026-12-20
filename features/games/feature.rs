//! Games: a library of games a DSP's members play, each a page of its own that the Games
//! page shows. Its README says more.
mod api;
mod backend;

/// What its API answers with, which the app writes to TypeScript.
pub use api::types::{
    Game, GamesLibrary, Introduction, Wordy, WordyGuess, WordyMark, WordyOutcome,
};
pub use backend::DOMAIN;

use dispatch_core::db::{Kind, Migration, OwnMigrations, migrations::Apply::Sql};
use dispatch_core::manifest::{Deleting, Feature, feature, optional, perm};

pub const FEATURE: Feature = Feature {
    place: 190,
    switch: optional("games", "Games", &[]),
    permissions: &[perm("games.play", "Play Games", 200)],
    routes: api::routes::routes,
    tables: &[
        ("platform", &["games_wordy_days"]),
        ("dsp", &["games_wordy", "games_introduced"]),
    ],
    domains: &[backend::DOMAIN],
    own_migrations: &[
        OwnMigrations {
            kind: Kind::PLATFORM,
            list: &[Migration {
                id: 1,
                name: "wordy_days",
                apply: Sql(include_str!("migrations/platform/0001_wordy_days.sql")),
            }],
        },
        OwnMigrations {
            kind: Kind::DSP,
            list: &[
                Migration {
                    id: 1,
                    name: "games",
                    apply: Sql(include_str!("migrations/dsp/0001_games.sql")),
                },
                Migration {
                    id: 2,
                    name: "introduced",
                    apply: Sql(include_str!("migrations/dsp/0002_introduced.sql")),
                },
            ],
        },
    ],
    // Its one platform table is every DSP's alike, each day's word: no row of it is a DSP's.
    deleting: Deleting {
        forget: Some(|_, _| Ok(())),
        ..Deleting::NONE
    },
    ..feature("games")
};

/// Its API types, which the app's export writes to TypeScript in its `api/generated/`.
#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    dispatch_core::typescript!(
        cfg,
        Game,
        GamesLibrary,
        Introduction,
        WordyMark,
        WordyOutcome,
        WordyGuess,
        Wordy,
    )
}
