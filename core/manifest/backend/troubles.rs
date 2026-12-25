//! The troubles slot: what of a feature's is broken at a DSP now, as its own phone out of reach.
//! Core adds what it knows of itself, a connection or a collection, keeps the list and tells the
//! platform owner (`platform_owner::troubles`), who alone sees it.
use crate::{
    Result,
    accounts::api::types::Dsp,
    db::Store,
    manifest::{Feature, Registry},
};

/// Something broken.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    /// What it is, among its owner's at the DSP, the same for as long as it's broken: the platform
    /// owner is emailed once for each.
    pub id: String,
    /// How the platform owner reads it, on the pages and in the email, in a few plain words.
    pub words: String,
}

/// What is broken at the DSP at a time, in milliseconds since the epoch. Asked of each active DSP
/// with the feature on, once a minute, so it reads only a few rows.
pub type Troubles = fn(&Store, &Dsp, i64) -> Result<Vec<Trouble>>;

impl Registry {
    /// Each feature that says what of its own is broken, with how.
    pub(crate) fn troubles(&self) -> impl Iterator<Item = (&'static Feature, Troubles)> {
        self.features
            .iter()
            .filter_map(|feature| Some((*feature, feature.troubles?)))
    }
}
