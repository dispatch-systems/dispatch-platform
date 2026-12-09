//! What Dispatch Phone exposes to every other feature and agent tool: `automated_texts`, through its
//! contract (`dispatch_communications_contract`).
use super::automated;
use dispatch_communications_contract::{Asked, AutomatedTexts, Outcome, Phone, Unready};
use dispatch_core::{Result, accounts::Context, db::Store};

/// Dispatch Phone's automated texts, as its contract says.
pub(crate) struct Exposed;
pub(crate) static EXPOSED: Exposed = Exposed;

impl AutomatedTexts for Exposed {
    fn phones(&self, db: &Store, dsp: &str) -> Result<Vec<Phone>> {
        automated::phones(db, dsp, dispatch_core::db::now())
    }
    fn unready(&self, db: &Store, dsp: &str, from: &str) -> Result<Option<Unready>> {
        automated::unready(db, dsp, from, dispatch_core::db::now())
    }
    fn may_text(&self, db: &Store, c: &Context, from: &str) -> Result<bool> {
        automated::may_text(db, c, from)
    }
    fn ask(&self, db: &Store, dsp: &str, text: &Asked<'_>) -> Result<()> {
        automated::ask(db, dsp, text, dispatch_core::db::now())
    }
    fn outcomes(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[String],
    ) -> Result<Vec<(String, Outcome)>> {
        automated::outcomes(db, dsp, automation, keys)
    }
}

#[cfg(test)]
#[path = "../tests/backend/exposed.rs"]
mod tests;
