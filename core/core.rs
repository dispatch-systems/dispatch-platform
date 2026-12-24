//! Dispatch's core: the platform with every collector and feature removed. Each part is a
//! directory of its own whose module root is its `backend/mod.rs`. Core names no collector or
//! feature: it reaches them through the registry the app installs at startup (`manifest`).
#[path = "accounts/backend/mod.rs"]
pub mod accounts;
#[path = "backups/backend/mod.rs"]
pub mod backups;
#[path = "collection/backend/mod.rs"]
pub mod collection;
#[path = "db/backend/mod.rs"]
pub mod db;
#[path = "foundation/backend/mod.rs"]
pub mod foundation;
#[path = "manifest/backend/mod.rs"]
pub mod manifest;
#[path = "platform_owner/backend/mod.rs"]
pub mod platform_owner;
#[path = "server/backend/mod.rs"]
pub mod server;
#[path = "settings/backend/mod.rs"]
pub mod settings;
#[path = "support/backend/mod.rs"]
pub mod support;
#[path = "tenancy/backend/mod.rs"]
pub mod tenancy;
/// Core's test support, for core's tests and, behind the `testing` feature, every other
/// crate's.
#[cfg(any(test, feature = "testing"))]
#[path = "db/tests/support/common.rs"]
pub mod testing;

pub use foundation::error::{Code, Error, Result, ensure};
pub use server::state::{Changes, State, cancelled, supervise};

/// API types written to TypeScript, each by its file's path from the repository root, which
/// its type's `export_to` names, so ts-rs writes the imports between owners' folders from
/// there. The app's export test writes and checks them.
#[cfg(feature = "ts")]
pub type Typescript = std::collections::BTreeMap<std::path::PathBuf, String>;
/// Each of the types named, in TypeScript: `typescript!(cfg, Uniform, UniformFit)`.
#[cfg(feature = "ts")]
#[macro_export]
macro_rules! typescript {
    ($cfg:expr, $($ty:ty),* $(,)?) => {
        $crate::Typescript::from([$((
            <$ty as ::ts_rs::TS>::output_path().expect("named type"),
            <$ty as ::ts_rs::TS>::export_to_string($cfg)
                .expect("exportable type")
                .lines()
                .map(|line| format!("{}\n", line.trim_end()))
                .collect::<String>(),
        )),*])
    };
}

/// Every API type of core's in TypeScript, as each part lists its own.
#[cfg(feature = "ts")]
pub fn typescript(cfg: &ts_rs::Config) -> Typescript {
    let mut all = Typescript::new();
    all.extend(accounts::api::typescript(cfg));
    all.extend(backups::api::typescript(cfg));
    all.extend(collection::api::typescript(cfg));
    all.extend(foundation::config::typescript(cfg));
    all.extend(manifest::people::typescript(cfg));
    all.extend(platform_owner::api::typescript(cfg));
    all.extend(server::api::typescript(cfg));
    all.extend(settings::api::typescript(cfg));
    all.extend(support::api::typescript(cfg));
    all.extend(tenancy::api::typescript(cfg));
    all
}
