//! Delivery is resolved against current DSP contacts. A pinned contact that disappeared
//! never silently becomes another number or Slack account.
use super::{
    audience::Recipient,
    storage::{Automation, Text},
};
use crate::api::types::{Method, Options};
use dispatch_communications_contract::{
    self as texts, Asked, AutomatedTexts, ChatAsked, ChatWorkspace,
};
use dispatch_core::{Result, db::Store, ensure};
use std::collections::HashSet;

pub fn workspaces(db: &Store, dsp: &str) -> Result<Vec<ChatWorkspace>> {
    match texts::for_dsp(db, dsp)? {
        Some(sender) => sender.workspaces(db, dsp),
        None => Ok(vec![]),
    }
}

pub fn validate(db: &Store, dsp: &str, options: &Options, enabled: bool) -> Result<()> {
    let mut seen = HashSet::new();
    ensure(
        options.weekday < 7
            && options.overrides.len() <= 2000
            && options
                .overrides
                .iter()
                .all(|o| !o.code.is_empty() && o.code.len() <= 128 && seen.insert(&o.code)),
        "invalid_input",
        400,
    )?;
    let teams = workspaces(db, dsp)?;
    let phones = match texts::for_dsp(db, dsp)? {
        Some(sender) => sender.phones(db, dsp)?,
        None => vec![],
    };
    for d in std::iter::once(&options.delivery).chain(options.overrides.iter().map(|o| &o.delivery))
    {
        ensure(
            d.sender.chars().count() <= 64
                && !d.sender.chars().any(char::is_control)
                && [&d.phone, &d.team, &d.number, &d.account]
                    .iter()
                    .all(|v| v.len() <= 128),
            "invalid_input",
            400,
        )?;
        if enabled && d.method != Method::Slack {
            ensure(
                phones.iter().any(|p| p.id == d.phone),
                "automations_no_phone",
                409,
            )?;
        }
        if enabled && d.method != Method::Sms {
            ensure(
                !d.sender.trim().is_empty() && teams.iter().any(|t| t.id == d.team),
                "automations_no_workspace",
                409,
            )?;
        }
    }
    Ok(())
}

pub struct Delivery<'a> {
    pub db: &'a Store,
    pub dsp: &'a str,
    pub sender: &'a dyn AutomatedTexts,
    pub automation: &'a Automation,
    pub until: i64,
    pub teams: Vec<ChatWorkspace>,
}
impl Delivery<'_> {
    pub fn ask(&self, person: &Recipient, text: &mut Text) -> Option<String> {
        let a = self.automation;
        let custom = a
            .options
            .overrides
            .iter()
            .find(|o| Some(&o.code) == person.code.as_ref());
        let d = custom.map_or(&a.options.delivery, |o| &o.delivery);
        if d.method != Method::Sms {
            text.channel = "slack".into();
            if !self.teams.iter().any(|t| t.id == d.team) {
                return Some("workspace_off".into());
            }
            let mut matches = person
                .accounts
                .iter()
                .filter(|c| c.team == d.team && (d.account.is_empty() || c.id == d.account));
            if let Some(account) = matches.next() {
                if matches.next().is_some() {
                    return Some("ambiguous_account".into());
                }
                let ask = ChatAsked {
                    key: &text.key,
                    automation: &a.id,
                    name: d.sender.trim(),
                    team: &d.team,
                    user: &account.id,
                    body: &text.body,
                    until: self.until,
                };
                return self
                    .sender
                    .ask_chat(self.db, self.dsp, &ask)
                    .err()
                    .map(|e| e.code.to_string());
            }
            if d.method != Method::Fallback || !d.account.is_empty() {
                return Some("no_account".into());
            }
            text.channel = "fallback".into();
        }
        let Some((_, number)) = person
            .numbers
            .iter()
            .find(|(c, _)| d.number.is_empty() || d.number == c.id)
        else {
            return Some("no_number".into());
        };
        let from = if custom.is_none() { &a.phone } else { &d.phone };
        let ask = Asked {
            key: &text.key,
            automation: &a.id,
            name: &a.name,
            from,
            to: number,
            body: &text.body,
            until: self.until,
        };
        self.sender
            .ask(self.db, self.dsp, &ask)
            .err()
            .map(|e| e.code.to_string())
    }
}
