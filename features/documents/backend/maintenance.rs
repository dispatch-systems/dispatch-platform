//! Documents's upkeep. Every minute, sharing the folder with who joined the team and taking it
//! back from who left, and letting go of the copies of DSPs' Drives nobody has looked at for
//! two hours. Hourly, noticing a Google connection that stopped working, so the page says so
//! and the owner can reconnect before someone finds out by trying, and checking the sharing
//! against Google's own list, which looks at the copy too.
use super::{access, google::Google, mirror, storage::DocumentsStore, team};
use dispatch_core::{
    Error, State,
    foundation::observability,
    manifest::{Maintenance, Upkeep},
};
use futures_util::{StreamExt, stream};
use serde_json::json;
use std::{sync::Arc, time::Duration};

pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60 * 60),
    run: check,
};
pub const TEAM: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: follow,
};

/// Each pass checks DSPs in short database turns and shares at most two folders at
/// once. The scheduler supervises the pass; no detached syncs pile up between ticks.
fn follow(state: Arc<State>, due: bool) -> Upkeep {
    Box::pin(async move {
        if !due {
            return;
        }
        mirror::sweep();
        if Google::of(&state.config).is_err() {
            return;
        }
        let dsps = match state.read(|db| db.served_ids()).await {
            Ok(dsps) => dsps,
            Err(error) => return failed(&error),
        };
        stream::iter(dsps)
            .map(|dsp| {
                let state = state.clone();
                async move {
                    let selected = dsp.clone();
                    let changed = state
                        .read(move |db| {
                            Ok(db.serves_dsp(&selected)?
                                && db.feature_enabled(&selected, "documents")?
                                && db
                                    .documents_connection(&selected)?
                                    .is_some_and(|c| !c.broken)
                                && team::stale(db, &selected)?)
                        })
                        .await?;
                    if changed {
                        team::sync(&state, &dsp).await?;
                    }
                    dispatch_core::Result::Ok(())
                }
            })
            .buffer_unordered(2)
            .for_each(|result| async move {
                if let Err(error) = result {
                    failed(&error);
                }
            })
            .await;
    })
}

fn check(state: Arc<State>, due: bool) -> Upkeep {
    Box::pin(async move {
        if !due {
            return;
        }
        if !Google::available(&state.config) {
            return;
        }
        let dsps = match state.read(|db| db.served_ids()).await {
            Ok(dsps) => dsps,
            Err(error) => return failed(&error),
        };
        stream::iter(dsps)
            .map(|dsp| access::check(state.clone(), dsp))
            .buffer_unordered(2)
            .for_each(|result| async move {
                if let Err(error) = result {
                    failed(&error);
                }
            })
            .await;
    })
}

fn failed(error: &Error) {
    observability::event(
        "error",
        "documents_check_failed",
        json!({"error": error.code}),
    );
}
