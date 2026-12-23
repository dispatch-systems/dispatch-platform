//! Automations: texts a DSP's drivers on its own, as the evening before a shift, from templates
//! the DSP switches on and words itself. Its README says more.
mod api;
mod backend;

use dispatch_core::db::{
    Kind, Migration, OwnMigrations,
    migrations::Apply::{Code, Sql},
};
use dispatch_core::manifest::{Audit, Feature, feature, optional, perm};
use dispatch_core::tenancy::api::audit::AuditArea::Schedules;

pub const FEATURE: Feature = Feature {
    place: 97,
    switch: optional("automations", "Automations", &[]),
    permissions: &[
        perm("automations.view", "View Automations", 190),
        perm("automations.manage", "Create and change automations", 191)
            .implies(&["automations.view"]),
    ],
    routes: api::routes::routes,
    domains: &[backend::DOMAIN],
    tables: &[(
        "dsp",
        &[
            "automations",
            "automations_runs",
            "automations_texts",
            "automations_reviews",
        ],
    )],
    own_migrations: &[OwnMigrations {
        kind: Kind::DSP,
        list: &[
            Migration {
                id: 1,
                name: "automations",
                apply: Sql(include_str!("migrations/dsp/0001_automations.sql")),
            },
            Migration {
                id: 2,
                name: "delivery",
                apply: Code(backend::storage::add_delivery),
            },
            Migration {
                id: 3,
                name: "manual_runs",
                apply: Code(backend::manual::migrate),
            },
            Migration {
                id: 4,
                name: "next_week_name",
                apply: Code(backend::storage::rename_weekly),
            },
        ],
    }],
    maintenance: &[backend::runs::MAINTENANCE],
    demo: Some(backend::demo),
    audit: Audit {
        areas: &[("automations.", Schedules)],
        ..Audit::NONE
    },
    ..feature("automations")
};

/// Its API types, which the app's export writes to TypeScript in its `api/generated/`.
#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> dispatch_core::Typescript {
    use api::types::*;
    dispatch_core::typescript!(
        cfg,
        AutomationsOverview,
        Options,
        Destination,
        Override,
        Method,
        Workspace,
        Contact,
        Automation,
        LastRun,
        Phone,
        RunStatus,
        Template,
        Covers,
        Word,
        Preview,
        PreviewPerson,
        RunReview,
        RunRecipient,
        History,
        Run,
        RunDetails,
        SentText,
        Channel,
        TextOutcome
    )
}
