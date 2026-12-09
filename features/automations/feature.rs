//! Automations: TODO(scaffold): what it does for a DSP, in a sentence. Its README says more.
mod api;
mod backend;

/// What its API answers with, which the app writes to TypeScript.
pub use api::types::AutomationsSummary;
pub use backend::storage::{AutomationsItem, AutomationsStore};

use dispatch_core::db::{Kind, Migration, OwnMigrations, migrations::Apply::Sql};
use dispatch_core::manifest::{Feature, feature, optional, perm};

pub const FEATURE: Feature = Feature {
    place: 190,
    switch: optional("automations", "Automations", &[]),
    permissions: &[perm("automations.view", "View Automations", 190)],
    routes: api::routes::routes,
    tables: &[("dsp", &["automations_items"])],
    own_migrations: &[OwnMigrations {
        kind: Kind::DSP,
        list: &[Migration {
            id: 1,
            name: "automations",
            apply: Sql(include_str!("migrations/dsp/0001_automations.sql")),
        }],
    }],
    ..feature("automations")
};

/// Its API types, which the app's export writes to TypeScript in its `api/generated/`.
#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    dispatch_core::typescript!(cfg, AutomationsSummary)
}
