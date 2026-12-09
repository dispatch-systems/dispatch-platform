//! What Dispatch Phone exposes to every other feature and agent tool: `automated_texts`, through its
//! contract (`dispatch_communications_contract`).
use super::automated;
use dispatch_communications_contract::{Asked, AutomatedTexts, Outcome, Unready};
use dispatch_core::{Result, db::Store};

/// Dispatch Phone's automated texts, as its contract says.
pub(crate) struct Exposed;
pub(crate) static EXPOSED: Exposed = Exposed;

impl AutomatedTexts for Exposed {
    fn unready(&self, db: &Store, dsp: &str) -> Result<Option<Unready>> {
        automated::unready(db, dsp, dispatch_core::db::now())
    }
    fn ask(&self, db: &Store, dsp: &str, text: &Asked<'_>) -> Result<()> {
        automated::ask(db, dsp, text, dispatch_core::db::now())
    }
    fn outcomes(&self, db: &Store, dsp: &str, keys: &[String]) -> Result<Vec<(String, Outcome)>> {
        automated::outcomes(db, dsp, keys)
    }
}

#[cfg(test)]
#[path = "../tests/backend/exposed.rs"]
mod tests;
