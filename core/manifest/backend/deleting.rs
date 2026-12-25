//! The deleting slot: what a feature lets go of as a DSP is deleted for good, beyond the DSP's
//! own folder, which goes whole, and of one of its people as their account is deleted. Tenancy
//! deletes a DSP (`tenancy::deletion`): it asks each feature to give back what the DSP connected
//! through it, then deletes the DSP's rows with each feature's in one transaction, then its
//! folder, and tells each feature it's gone.
use crate::{
    Result, State,
    db::Store,
    manifest::{Registry, Upkeep},
};
use std::sync::Arc;

/// Deletes what a feature keeps of one of a DSP's people: the DSP, then the account.
pub type ForgetMember = fn(&Store, &str, &str) -> Result<()>;

/// What a feature lets go of as a DSP is deleted.
pub struct Deleting {
    /// Gives back what the DSP connected outside Dispatch through it, as a Slack workspace or a
    /// Google account, before anything of the DSP is deleted, whether or not the feature is on
    /// there. Best effort: a failure doesn't keep the DSP, so it logs its own.
    pub revoke: Option<fn(Arc<State>, String) -> Upkeep>,
    /// Deletes what it keeps of the DSP outside the DSP's folder, its rows in the platform's
    /// tables, in the transaction that deletes the DSP's rows there.
    pub forget: Option<fn(&Store, &str) -> Result<()>>,
    /// Deletes what it keeps of one of the DSP's people outside the DSP's folder, its rows of
    /// them in the platform's tables, as their account is deleted with their membership,
    /// whether or not the feature is on there.
    pub forget_member: Option<ForgetMember>,
    /// Lets go of what it holds of the DSP in memory, once the DSP is deleted.
    pub forgotten: Option<fn(&State, &str)>,
    /// Puts back, from the DSP's folder, what `forget` lets go of that the DSP can't do without,
    /// as a deleted DSP is restored from a backup, in the transaction that brings its rows back.
    /// What another DSP has taken since stays that DSP's: this one forgets it or, where it can't,
    /// an error stops the restore. Any DSP restored from one goes through it, so a feature also
    /// makes sure here that nothing the backup is too old to know of is let go of at once.
    pub restored: Option<fn(&Store, &str) -> Result<()>>,
}
impl Deleting {
    /// A feature keeping nothing of a DSP outside its folder.
    pub const NONE: Self = Self {
        revoke: None,
        forget: None,
        forget_member: None,
        forgotten: None,
        restored: None,
    };
}

/// Panics unless every feature keeping tables in the platform's database deletes a DSP's rows
/// of them, as a deleted DSP leaves nothing there.
pub(super) fn check(registry: &Registry) {
    for feature in registry.features {
        let platform = feature
            .tables
            .iter()
            .any(|(database, _)| *database == "platform");
        assert!(
            !platform || feature.deleting.forget.is_some(),
            "{} keeps tables in the platform's database, so it deletes a deleted DSP's rows of \
             them (`deleting.forget`)",
            feature.name
        );
    }
}
