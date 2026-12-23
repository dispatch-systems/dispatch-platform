//! Games: a library of games a DSP's members play, each a page of its own that the Games
//! page shows. Its README says more.
mod api;
mod backend;

/// What its API answers with, which the app writes to TypeScript.
pub use api::types::{
    Categories, CategoryGroup, CategoryResult, CategoryStats, Game, GameLeaderboard, GameRank,
    GameStanding, GamesLibrary, HubGame, HubTicket, HubToday, Huey, HueyResult, HueyRound,
    Introduction, PinCity, PinCityResult, PinCityRound, Slice, SliceResult, SliceRound, Vault,
    VaultGuess, VaultStats, Wordy, WordyGuess, WordyMark, WordyOutcome, WordyResult,
};
pub use backend::DOMAIN;

use dispatch_core::db::{Kind, Migration, OwnMigrations, migrations::Apply::Sql};
use dispatch_core::manifest::{
    Deleting, Feature, Loads, feature, optional, page_source_set_by, perm,
};

pub const FEATURE: Feature = Feature {
    place: 190,
    switch: optional("games", "Games", &[]),
    permissions: &[perm("games.play", "Play Games", 200)],
    routes: api::routes::routes,
    env: &[backend::hub::SETTINGS],
    maintenance: &[backend::hub::sync::MAINTENANCE],
    // The hub's own pages, which the Games page shows in a frame.
    page_sources: &[page_source_set_by(
        "games.hub",
        Loads::Frames,
        backend::hub::ORIGIN,
    )],
    tables: &[
        (
            "platform",
            &[
                "games_categories_days",
                "games_categories_players",
                "games_categories_plays",
                "games_hub_codes",
                "games_hub_dsps",
                "games_hub_members",
                "games_huey_days",
                "games_huey_players",
                "games_huey_plays",
                "games_huey_reports",
                "games_pin_city_days",
                "games_pin_city_players",
                "games_pin_city_plays",
                "games_slice_days",
                "games_slice_players",
                "games_slice_plays",
                "games_vault_days",
                "games_vault_players",
                "games_vault_plays",
                "games_wordy_days",
                "games_wordy_players",
                "games_wordy_plays",
            ],
        ),
        ("dsp", &["games_introduced"]),
    ],
    domains: &[backend::DOMAIN],
    own_migrations: &[
        OwnMigrations {
            kind: Kind::PLATFORM,
            list: &[
                Migration {
                    id: 1,
                    name: "wordy_days",
                    apply: Sql(include_str!("migrations/platform/0001_wordy_days.sql")),
                },
                Migration {
                    id: 2,
                    name: "wordy_plays",
                    apply: Sql(include_str!("migrations/platform/0002_wordy_plays.sql")),
                },
                Migration {
                    id: 3,
                    name: "huey",
                    apply: Sql(include_str!("migrations/platform/0003_huey.sql")),
                },
                Migration {
                    id: 4,
                    name: "vault",
                    apply: Sql(include_str!("migrations/platform/0004_vault.sql")),
                },
                Migration {
                    id: 5,
                    name: "huey_reports",
                    apply: Sql(include_str!("migrations/platform/0005_huey_reports.sql")),
                },
                Migration {
                    id: 6,
                    name: "categories",
                    apply: Sql(include_str!("migrations/platform/0006_categories.sql")),
                },
                Migration {
                    id: 7,
                    name: "slice",
                    apply: Sql(include_str!("migrations/platform/0007_slice.sql")),
                },
                Migration {
                    id: 8,
                    name: "pin_city",
                    apply: Sql(include_str!("migrations/platform/0008_pin_city.sql")),
                },
                Migration {
                    id: 9,
                    name: "hub",
                    apply: Sql(include_str!("migrations/platform/0009_hub.sql")),
                },
            ],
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
                Migration {
                    id: 3,
                    name: "wordy_plays_moved",
                    apply: Sql(include_str!("migrations/dsp/0003_wordy_plays_moved.sql")),
                },
            ],
        },
    ],
    demo: Some(backend::demo::demo),
    // A deleted DSP's players and their days go with it, and a removed member's with them.
    deleting: Deleting {
        forget: Some(backend::forget_dsp),
        forget_member: Some(backend::forget_member),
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
        Categories,
        CategoryGroup,
        CategoryResult,
        CategoryStats,
        Introduction,
        Huey,
        HueyResult,
        HueyRound,
        PinCity,
        PinCityResult,
        PinCityRound,
        Slice,
        SliceResult,
        SliceRound,
        Vault,
        VaultGuess,
        VaultStats,
        WordyMark,
        WordyOutcome,
        WordyGuess,
        WordyResult,
        Wordy,
        GameStanding,
        GameRank,
        GameLeaderboard,
        HubGame,
        HubTicket,
        HubToday,
    )
}
