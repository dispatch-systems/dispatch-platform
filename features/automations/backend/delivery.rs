//! Delivery is resolved against current DSP contacts. A pinned contact that disappeared
//! never silently becomes another number or Slack account.
use super::{
    audience::Recipient,
    storage::{Automation, Text},
};
use crate::api::types::{Contact, Destination, Method, Options};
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

pub(super) enum Target<'a> {
    Slack(&'a ChatWorkspace, &'a Contact),
    Sms(&'a Contact, &'a str),
}

impl Delivery<'_> {
    pub(super) fn settings(&self, person: &Recipient) -> &Destination {
        let options = &self.automation.options;
        options
            .overrides
            .iter()
            .find(|o| Some(&o.code) == person.code.as_ref())
            .map_or(&options.delivery, |o| &o.delivery)
    }

    pub(super) fn resolve<'a>(
        &'a self,
        person: &'a Recipient,
        channel: &mut String,
    ) -> std::result::Result<Target<'a>, &'static str> {
        let d = self.settings(person);
        if d.method != Method::Sms {
            *channel = "slack".into();
            let team = self
                .teams
                .iter()
                .find(|t| t.id == d.team)
                .ok_or("workspace_off")?;
            if d.sender.trim().is_empty() {
                return Err("no_sender");
            }
            let mut matches = person
                .accounts
                .iter()
                .filter(|c| c.team == d.team && (d.account.is_empty() || c.id == d.account));
            if let Some(account) = matches.next() {
                if matches.next().is_some() {
                    return Err("ambiguous_account");
                }
                return Ok(Target::Slack(team, account));
            }
            if d.method != Method::Fallback || !d.account.is_empty() {
                return Err("no_account");
            }
            *channel = "fallback".into();
        }
        let (contact, number) = person.sms.selected(&d.number)?;
        Ok(Target::Sms(contact, number))
    }

    pub fn ask(&self, person: &Recipient, text: &mut Text) -> Option<String> {
        let target = match self.resolve(person, &mut text.channel) {
            Err(why) => return Some(why.into()),
            Ok(target) => target,
        };
        self.queue(target, self.settings(person), &text.key, &text.body)
            .err()
            .map(|e| e.code.to_string())
    }

    pub(super) fn queue(
        &self,
        target: Target<'_>,
        d: &Destination,
        key: &str,
        body: &str,
    ) -> Result<bool> {
        let a = self.automation;
        match target {
            Target::Slack(team, account) => self.sender.ask_chat(
                self.db,
                self.dsp,
                &ChatAsked {
                    key,
                    automation: &a.id,
                    name: d.sender.trim(),
                    team: &team.id,
                    user: &account.id,
                    body,
                    until: self.until,
                },
            ),
            Target::Sms(_, number) => self.sender.ask(
                self.db,
                self.dsp,
                &Asked {
                    key,
                    automation: &a.id,
                    name: &a.name,
                    from: &d.phone,
                    to: number,
                    body,
                    until: self.until,
                },
            ),
        }
    }
}
