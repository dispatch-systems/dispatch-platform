//! What Dispatch Phone exposes to every other feature and agent tool: `automated_texts`, through its
//! contract (`dispatch_communications_contract`).
use super::{audited, automated, automated_chat};
use dispatch_communications_contract::{
    Asked, AutomatedTexts, ChatAsked, ChatWorkspace, Outcome, Phone, Request, Unready,
};
use dispatch_core::{Result, accounts::Context, db::Store};

/// Dispatch Phone's automated texts, as its contract says.
pub(crate) struct Exposed;
pub(crate) static EXPOSED: Exposed = Exposed;

impl AutomatedTexts for Exposed {
    fn progress(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[&str],
    ) -> Result<std::collections::HashMap<String, dispatch_communications_contract::Progress>> {
        super::progress::progress(db, dsp, automation, keys)
    }
    fn ask_audited(
        &self,
        db: &Store,
        dsp: &str,
        request: Request<'_>,
        audit: &dyn Fn() -> Result<()>,
    ) -> Result<()> {
        audited::ask(db, dsp, request, audit)
    }
    fn sms_destination(&self, number: &str) -> Option<String> {
        super::phone::numbers::normal(number)
    }
    fn may_chat(&self, c: &Context) -> bool {
        c.can("communications.use")
    }
    fn workspaces(&self, db: &Store, dsp: &str) -> Result<Vec<ChatWorkspace>> {
        automated_chat::workspaces(db, dsp)
    }
    fn ask_chat(&self, db: &Store, dsp: &str, text: &ChatAsked<'_>) -> Result<bool> {
        automated_chat::ask(db, dsp, text)
    }
    fn chat_outcomes(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[String],
    ) -> Result<Vec<(String, Outcome)>> {
        automated_chat::outcomes(db, dsp, automation, keys)
    }

    fn phones(&self, db: &Store, dsp: &str) -> Result<Vec<Phone>> {
        automated::phones(db, dsp, dispatch_core::db::now())
    }
    fn unready(&self, db: &Store, dsp: &str, from: &str) -> Result<Option<Unready>> {
        automated::unready(db, dsp, from, dispatch_core::db::now())
    }
    fn may_text(&self, db: &Store, c: &Context, from: &str) -> Result<bool> {
        automated::may_text(db, c, from)
    }
    fn ask(&self, db: &Store, dsp: &str, text: &Asked<'_>) -> Result<bool> {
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
