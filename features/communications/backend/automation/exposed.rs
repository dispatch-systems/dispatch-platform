//! What Dispatch Phone exposes to every other feature and agent tool: `automated_texts`, through its
//! contract (`dispatch_communications_contract`).
use super::{audited, chat, progress, sms};
use crate::backend::phone::numbers;
use dispatch_communications_contract::{
    AutomatedTexts, ChatWorkspace, Outcome, Phone, Request, Unready,
};
use dispatch_core::{Result, accounts::Context, db::Store};
use std::collections::HashMap;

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
    ) -> Result<HashMap<String, dispatch_communications_contract::Progress>> {
        progress::progress(db, dsp, automation, keys)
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
        numbers::normal(number)
    }
    fn may_chat(&self, c: &Context) -> bool {
        c.can("communications.use")
    }
    fn workspaces(&self, db: &Store, dsp: &str) -> Result<Vec<ChatWorkspace>> {
        chat::workspaces(db, dsp)
    }
    fn phones(&self, db: &Store, dsp: &str) -> Result<Vec<Phone>> {
        sms::phones(db, dsp, dispatch_core::db::now())
    }
    fn shown_phones(&self, db: &Store, c: &Context) -> Result<Vec<Phone>> {
        sms::shown_phones(db, c)
    }
    fn unready(&self, db: &Store, dsp: &str, from: &str) -> Result<Option<Unready>> {
        sms::unready(db, dsp, from, dispatch_core::db::now())
    }
    fn may_text(&self, db: &Store, c: &Context, from: &str) -> Result<bool> {
        sms::may_text(db, c, from)
    }
    fn ask(&self, db: &Store, dsp: &str, request: Request<'_>) -> Result<bool> {
        match request {
            Request::Sms(text) => sms::ask(db, dsp, &text, dispatch_core::db::now()),
            Request::Slack(chat) => chat::ask(db, dsp, &chat),
        }
    }
    fn outcomes(
        &self,
        db: &Store,
        dsp: &str,
        automation: &str,
        keys: &[String],
    ) -> Result<Vec<(String, Outcome)>> {
        let went: HashMap<_, _> = sms::outcomes(db, dsp, automation, keys)?
            .into_iter()
            .chain(chat::outcomes(db, dsp, automation, keys)?)
            .collect();
        Ok(keys
            .iter()
            .filter_map(|key| Some((key.clone(), went.get(key)?.clone())))
            .collect())
    }
}

#[cfg(test)]
#[path = "../../tests/backend/automation/exposed.rs"]
mod tests;
