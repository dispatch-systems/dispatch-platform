//! Core's own databases, and the migrations core's parts add to them. Collectors and
//! features declare theirs in their manifests. See `migrations` for the rules.
//! Each 0001 creates what a new database needs and changes nothing on a database
//! that older code created, which is how those were adopted.
use super::{
    Db,
    migrations::{Apply::Code, Apply::Sql, Kind, Migration, Migrations, add_column},
};
use crate::{Result, manifest::Tables};

/// The platform's accounts, the environment's jobs and each DSP's own database.
pub const DATABASES: &[Kind] = &[Kind::PLATFORM, Kind::JOBS, Kind::DSP];
pub const MIGRATIONS: &[Migrations] = &[
    Migrations {
        kind: Kind::PLATFORM,
        list: PLATFORM,
    },
    Migrations {
        kind: Kind::JOBS,
        list: JOBS,
    },
    Migrations {
        kind: Kind::DSP,
        list: DSP,
    },
];

/// The tables core keeps: in its own databases, and in every database that holds them,
/// beside the tables of the owner that declares the database. Core's parts share them, as
/// they share its databases.
pub const TABLES: Tables = &[
    (
        "platform",
        &[
            "users",
            "sessions",
            "session_metadata",
            "session_security",
            "resets",
            "throttle",
            "passkeys",
            "account_passkeys",
            "authenticator_apps",
            "recovery_codes",
            "security_challenges",
            "dsps",
            "dsp_features",
            "dsp_deletions",
            "demo_requests",
            "demo_messages",
            "demo_notices",
            "troubles",
            "backup_schedules",
            "backup_rules",
            "backups",
            "feature_availability",
            "memberships",
            "roles",
            "invitations",
            "audit",
            "outbox",
            "invitation_routes",
            "account_links",
            // AI Support's, kept for a rollback alone (`ops/rollback-storage.md`).
            "support_tickets",
            "support_messages",
            "support_attachments",
            "support_proposals",
            "support_approvals",
            "support_jobs",
            "support_evidence",
            "support_notifications",
            "support_github_events",
        ],
    ),
    ("jobs", &["jobs", "job_metrics", "live_reads", "live_days"]),
    (
        "dsp",
        &[
            "settings",
            "collection_schedules",
            "users",
            "memberships",
            "roles",
            "beta_testers",
            "sessions",
            "session_metadata",
            "session_security",
            "security_challenges",
            "resets",
            "recovery_codes",
            "authenticator_apps",
            "account_passkeys",
            "invitations",
            "member_preferences",
        ],
    ),
    // Every database records the migrations it ran, the features' own by feature, and each
    // of a DSP's whose it is. Each collector's holds its connection and its running
    // collection's live results.
    (
        "*",
        &[
            "schema_migrations",
            "owner_migrations",
            "storage_identity",
            "connections",
            "collection_live_runs",
            "collection_live_items",
        ],
    ),
];

const PLATFORM: &[Migration] = &[
    Migration {
        id: 1,
        name: "baseline",
        apply: Sql(include_str!("../migrations/platform/0001_baseline.sql")),
    },
    // The baseline has these columns. A database older than each of them gained it
    // from that release's startup, or gains it here.
    Migration {
        id: 2,
        name: "role_columns_and_indexes",
        apply: Code(role_columns),
    },
    Migration {
        id: 3,
        name: "audit_actor_name",
        apply: Code(audit_actor_name),
    },
    Migration {
        id: 4,
        name: "audit_data_and_shown",
        apply: Code(audit_data_and_shown),
    },
    Migration {
        id: 5,
        name: "outbox_context",
        apply: Code(outbox_context),
    },
    Migration {
        id: 6,
        name: "account_security",
        apply: Sql(include_str!(
            "../../accounts/migrations/platform/0006_account_security.sql"
        )),
    },
    Migration {
        id: 7,
        name: "dsp_features",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0007_dsp_features.sql"
        )),
    },
    Migration {
        id: 8,
        name: "security_hardening",
        apply: Code(security_hardening),
    },
    Migration {
        id: 9,
        name: "features_kept_on",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0009_features_kept_on.sql"
        )),
    },
    Migration {
        id: 12,
        name: "scorecard_feature",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0012_scorecard_feature.sql"
        )),
    },
    Migration {
        id: 17,
        name: "feature_availability",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0017_feature_availability.sql"
        )),
    },
    Migration {
        id: 18,
        name: "feature_shown",
        apply: Code(feature_shown),
    },
    Migration {
        id: 19,
        name: "dsp_codes",
        apply: Code(dsp_codes),
    },
    Migration {
        id: 20,
        name: "dsp_directories",
        apply: Code(dsp_directories),
    },
    Migration {
        id: 23,
        name: "ai_support",
        apply: Sql(include_str!("../migrations/platform/0023_ai_support.sql")),
    },
    Migration {
        id: 24,
        name: "feature_beta",
        apply: Code(feature_beta),
    },
    Migration {
        id: 25,
        name: "dsp_deletions",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0025_dsp_deletions.sql"
        )),
    },
    Migration {
        id: 26,
        name: "dsp_backups",
        apply: Sql(include_str!(
            "../../backups/migrations/platform/0026_dsp_backups.sql"
        )),
    },
    Migration {
        id: 27,
        name: "feature_defaults",
        apply: Code(feature_defaults),
    },
    Migration {
        id: 28,
        name: "deleted_dsp_code",
        apply: Code(deleted_dsp_code),
    },
    Migration {
        id: 29,
        name: "dsp_custom_ids",
        apply: Code(dsp_custom_ids),
    },
    Migration {
        id: 30,
        name: "demo_requests",
        apply: Sql(include_str!(
            "../../platform_owner/migrations/platform/0030_demo_requests.sql"
        )),
    },
    Migration {
        id: 31,
        name: "deleted_demo_requests",
        apply: Code(deleted_demo_requests),
    },
    Migration {
        id: 32,
        name: "demo_messages",
        apply: Sql(include_str!(
            "../../platform_owner/migrations/platform/0032_demo_messages.sql"
        )),
    },
    Migration {
        id: 33,
        name: "demo_conversations",
        apply: Code(demo_conversations),
    },
    Migration {
        id: 34,
        name: "audit_by_action",
        apply: Sql(include_str!(
            "../../tenancy/migrations/platform/0034_audit_by_action.sql"
        )),
    },
    Migration {
        id: 35,
        name: "browser_notices",
        apply: Code(browser_notices),
    },
    Migration {
        id: 36,
        name: "account_links",
        apply: Sql(include_str!(
            "../../accounts/migrations/platform/0036_account_links.sql"
        )),
    },
    Migration {
        id: 37,
        name: "troubles",
        apply: Sql(include_str!(
            "../../platform_owner/migrations/platform/0037_troubles.sql"
        )),
    },
];
const JOBS: &[Migration] = &[
    Migration {
        id: 1,
        name: "baseline",
        apply: Sql(include_str!("../migrations/jobs/0001_baseline.sql")),
    },
    Migration {
        id: 2,
        name: "scorecard_kind",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0002_scorecard_kind.sql"
        )),
    },
    Migration {
        id: 3,
        name: "routes_kind",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0003_routes_kind.sql"
        )),
    },
    Migration {
        id: 4,
        name: "dvic_kind",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0004_dvic_kind.sql"
        )),
    },
    Migration {
        id: 5,
        name: "open_kinds",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0005_open_kinds.sql"
        )),
    },
    Migration {
        id: 6,
        name: "live_reads",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0006_live_reads.sql"
        )),
    },
    Migration {
        id: 7,
        name: "live_days_stopping",
        apply: Code(live_days_stopping),
    },
    Migration {
        id: 8,
        name: "jobs_completed",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0008_jobs_completed.sql"
        )),
    },
    Migration {
        id: 9,
        name: "one_active_provider",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0009_one_active_provider.sql"
        )),
    },
    Migration {
        id: 10,
        name: "jobs_by_kind",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0010_jobs_by_kind.sql"
        )),
    },
    Migration {
        id: 11,
        name: "jobs_platform_owner",
        apply: Code(jobs_platform_owner),
    },
    Migration {
        id: 12,
        name: "jobs_outcomes",
        apply: Sql(include_str!(
            "../../collection/migrations/jobs/0012_jobs_outcomes.sql"
        )),
    },
];
const DSP: &[Migration] = &[
    Migration {
        id: 1,
        name: "baseline",
        apply: Sql(include_str!("../migrations/dsp/0001_baseline.sql")),
    },
    Migration {
        id: 3,
        name: "scorecard_collection",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0003_scorecard_collection.sql"
        )),
    },
    Migration {
        id: 4,
        name: "routes_collection",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0004_routes_collection.sql"
        )),
    },
    Migration {
        id: 5,
        name: "storage_identity",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0005_storage_identity.sql"
        )),
    },
    Migration {
        id: 6,
        name: "dvic_collection",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0006_dvic_collection.sql"
        )),
    },
    Migration {
        id: 8,
        name: "open_collections",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0008_open_collections.sql"
        )),
    },
    Migration {
        id: 12,
        name: "accounts",
        apply: Sql(include_str!(
            "../../accounts/migrations/dsp/0012_accounts.sql"
        )),
    },
    Migration {
        id: 13,
        name: "schedule_rules",
        apply: Sql(include_str!(
            "../../collection/migrations/dsp/0013_schedule_rules.sql"
        )),
    },
    Migration {
        id: 14,
        name: "beta_testers",
        apply: Sql(include_str!(
            "../../tenancy/migrations/dsp/0014_beta_testers.sql"
        )),
    },
    Migration {
        id: 15,
        name: "member_preferences",
        apply: Sql(include_str!(
            "../../accounts/migrations/dsp/0015_member_preferences.sql"
        )),
    },
    Migration {
        id: 16,
        name: "browser_notices",
        apply: Code(browser_notices),
    },
    Migration {
        id: 17,
        name: "invitations_platform_owner",
        apply: Code(invitations_platform_owner),
    },
];
// When each live day's stop began: once it has, the day reads no more and its stop is
// finished first, after a restart too (`collection/backend/readers`).
fn live_days_stopping(db: &Db) -> Result<()> {
    add_column(db, "live_days", "stopping_at", "INTEGER")
}
// The platform owner who asked for a job as the DSP's person their account is linked to, whose
// access it runs with. The previous release never reads it, and holds the job to that person's
// own role.
fn jobs_platform_owner(db: &Db) -> Result<()> {
    add_column(db, "jobs", "platform_owner_id", "TEXT")
}
// The same of an invitation, which stands on that platform owner's access.
fn invitations_platform_owner(db: &Db) -> Result<()> {
    add_column(db, "invitations", "platform_owner_id", "TEXT")
}
fn role_columns(db: &Db) -> Result<()> {
    add_column(db, "memberships", "role_id", "TEXT REFERENCES roles(id)")?;
    add_column(db, "invitations", "role_id", "TEXT")?;
    // Here rather than in the baseline, which would fail on a database without the columns.
    db.0.execute_batch(
        "CREATE INDEX IF NOT EXISTS memberships_role ON memberships(role_id); \
        CREATE INDEX IF NOT EXISTS invitations_role ON invitations(role_id) WHERE used_at IS NULL;",
    )?;
    Ok(())
}
// Names the actor once their account is deleted.
/// Whether a DSP's members see a feature it has switched on: the platform owner may hide one
/// from them while it keeps running. Shown unless hidden.
fn feature_shown(db: &Db) -> Result<()> {
    add_column(
        db,
        "dsp_features",
        "shown",
        "INTEGER NOT NULL DEFAULT 1 CHECK (shown IN (0, 1))",
    )
}
/// Whether a feature hidden from a DSP's members is in beta there: its beta testers see it.
/// Stored as hidden as well, so a release before beta keeps it from everyone else.
fn feature_beta(db: &Db) -> Result<()> {
    add_column(
        db,
        "dsp_features",
        "beta",
        "INTEGER NOT NULL DEFAULT 0 CHECK (beta IN (0, 1))",
    )
}
// What each feature and part defaulted to when the server last started, so a default changed
// later leaves every DSP as it was: none until a start records them.
fn feature_defaults(db: &Db) -> Result<()> {
    add_column(
        db,
        "feature_availability",
        "default_on",
        "INTEGER CHECK (default_on IN (0, 1))",
    )
}
// Each DSP's short code, which names its address, in lowercase: none until it is set up.
// No two DSPs share one.
fn dsp_codes(db: &Db) -> Result<()> {
    add_column(db, "dsps", "code", "TEXT")?;
    db.0.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS dsps_code ON dsps(code)")?;
    Ok(())
}
// What still refers to a DSP's people once their accounts are its own: who did what, by an
// id no platform account has; whose DSP a queued message is for; and which DSP's directory
// holds each invitation, as its link names only its token.
fn dsp_directories(db: &Db) -> Result<()> {
    add_column(db, "audit", "member_id", "TEXT")?;
    add_column(db, "outbox", "dsp_id", "TEXT")?;
    db.0.execute_batch(
        "CREATE TABLE IF NOT EXISTS invitation_routes (hash TEXT PRIMARY KEY, \
         dsp_id TEXT NOT NULL REFERENCES dsps(id))",
    )?;
    Ok(())
}
// When an account began being told of sign-ins from browsers it hadn't signed in from: its
// first sign-in since. Nobody hears of a browser they used before then.
fn browser_notices(db: &Db) -> Result<()> {
    add_column(db, "users", "browser_notices_at", "INTEGER")
}
fn audit_actor_name(db: &Db) -> Result<()> {
    add_column(db, "audit", "actor_name", "TEXT")
}
// What a queued message was for, so Diagnostics can follow an invitation from the email
// to the moment it is accepted. Mail queued before this has none.
fn outbox_context(db: &Db) -> Result<()> {
    add_column(db, "outbox", "kind", "TEXT")?;
    add_column(db, "outbox", "invitation_hash", "TEXT")?;
    add_column(db, "outbox", "user_id", "TEXT")
}
// data: who or what an event touched, and the values it changed, as JSON.
// shown: set when a platform owner acted in a DSP that shows Platform support.
fn audit_data_and_shown(db: &Db) -> Result<()> {
    add_column(db, "audit", "data", "TEXT")?;
    add_column(db, "audit", "shown", "INTEGER")
}

fn security_hardening(db: &Db) -> Result<()> {
    db.0.execute_batch(include_str!(
        "../../accounts/migrations/platform/0008_security_hardening.sql"
    ))?;
    add_column(
        db,
        "throttle",
        "namespace",
        "TEXT NOT NULL DEFAULT 'legacy'",
    )?;
    db.0.execute_batch(
        "CREATE INDEX IF NOT EXISTS throttle_namespace_expiry ON throttle(namespace, reset_at)",
    )?;
    Ok(())
}

fn deleted_dsp_code(db: &Db) -> Result<()> {
    add_column(db, "dsp_deletions", "code", "TEXT")
}
// When the platform owner deleted a request for a demo. What it held is emptied then, and its row
// stays for the site's ID for it alone, so the site sending that one again doesn't bring it back.
fn deleted_demo_requests(db: &Db) -> Result<()> {
    add_column(db, "demo_requests", "deleted_at", "TEXT")
}
// What a request's conversation needs of the request itself: the part of the reply address that
// is its alone, given at the owner's first reply, by which an answer finds it; and whether an
// answer has come that the owner hasn't read. And what deleting a request takes with it, done
// here, as the request is marked deleted, so that the release before this one, which knows
// nothing of conversations, deletes one whole too if Production is put back on it: the
// conversation, the request's own part of it, and every email about it the outbox holds, a
// reply or a notice, sent or still to be: the mail log no longer lists them, and what
// development captured of them goes with their rows (`mail::forget_captured`).
fn demo_conversations(db: &Db) -> Result<()> {
    add_column(db, "demo_requests", "reply_token", "TEXT")?;
    add_column(db, "demo_requests", "unread", "INTEGER NOT NULL DEFAULT 0")?;
    db.0.execute_batch(
        "CREATE UNIQUE INDEX IF NOT EXISTS demo_requests_reply_token \
         ON demo_requests(reply_token) WHERE reply_token IS NOT NULL;
         CREATE TRIGGER IF NOT EXISTS demo_requests_deleted \
         AFTER UPDATE OF deleted_at ON demo_requests WHEN NEW.deleted_at IS NOT NULL BEGIN \
           DELETE FROM outbox WHERE \
             id IN (SELECT mail_id FROM demo_messages WHERE request_id=NEW.id) OR \
             id IN (SELECT mail_id FROM demo_notices WHERE request_id=NEW.id); \
           DELETE FROM demo_messages WHERE request_id=NEW.id; \
           DELETE FROM demo_notices WHERE request_id=NEW.id; \
           UPDATE demo_requests SET reply_token=NULL,unread=0 WHERE id=NEW.id; \
         END;",
    )?;
    Ok(())
}
// The ID each DSP's custom features are owned by, apart from its short code, so a feature's
// folder never names the DSP: a random one for each DSP, as each new DSP is given. No two DSPs
// share one, and a deletion keeps it until it finishes, as it keeps the code.
fn dsp_custom_ids(db: &Db) -> Result<()> {
    add_column(db, "dsps", "custom_id", "TEXT")?;
    db.0.execute_batch("CREATE UNIQUE INDEX IF NOT EXISTS dsps_custom_id ON dsps(custom_id)")?;
    add_column(db, "dsp_deletions", "custom_id", "TEXT")?;
    let dsps: Vec<(String,)> = db.query_as("SELECT id FROM dsps WHERE custom_id IS NULL", [])?;
    for (dsp,) in dsps {
        db.exec(
            "UPDATE dsps SET custom_id=? WHERE id=?",
            [crate::foundation::crypto::custom_id()?, dsp],
        )?;
    }
    Ok(())
}
