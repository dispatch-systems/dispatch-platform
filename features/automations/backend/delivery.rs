//! Delivery is resolved against current DSP contacts. A pinned contact that disappeared
//! never silently becomes another number or Slack account.
use super::{audience::Recipient, storage::Automation};
use crate::api::types::{Channel, Contact, Destination, Method, Options};
use dispatch_communications_contract::{
    self as texts, Asked, AutomatedTexts, ChatAsked, ChatWorkspace, Request,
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

/// Whom a message goes to on a channel, and the name it goes under there.
#[derive(Clone, Copy)]
pub(crate) enum To<'a> {
    Sms {
        name: &'a str,
        from: &'a str,
        number: &'a str,
    },
    Slack {
        name: &'a str,
        team: &'a str,
        user: &'a str,
    },
}

/// What an automation sends, asked for once by its `key`, and the latest it may go.
pub(crate) struct Message<'a> {
    pub key: &'a str,
    pub automation: &'a str,
    pub body: &'a str,
    pub until: i64,
}

/// Queues `message` for `to`, held until its `audit` is written where one is given.
pub(crate) fn queue(
    db: &Store,
    dsp: &str,
    sender: &dyn AutomatedTexts,
    to: To<'_>,
    message: Message<'_>,
    audit: Option<&dyn Fn() -> Result<()>>,
) -> Result<()> {
    let Message {
        key,
        automation,
        body,
        until,
    } = message;
    let request = match to {
        To::Sms { name, from, number } => Request::Sms(Asked {
            key,
            automation,
            name,
            from,
            to: number,
            body,
            until,
        }),
        To::Slack { name, team, user } => Request::Slack(ChatAsked {
            key,
            automation,
            name,
            team,
            user,
            body,
            until,
        }),
    };
    match audit {
        Some(audit) => sender.ask_audited(db, dsp, request, audit),
        None => sender.ask(db, dsp, request).map(|_| ()),
    }
}

/// An automation's messages to the people it writes to, each sent as its settings say.
pub(super) struct Delivery<'a> {
    db: &'a Store,
    dsp: &'a str,
    sender: &'a dyn AutomatedTexts,
    pub automation: &'a Automation,
    until: i64,
    teams: Vec<ChatWorkspace>,
}

pub(super) enum Target<'a> {
    Slack(&'a ChatWorkspace, &'a Contact),
    Sms(&'a Contact, &'a str),
}

impl<'d> Delivery<'d> {
    pub fn new(
        db: &'d Store,
        dsp: &'d str,
        sender: &'d dyn AutomatedTexts,
        automation: &'d Automation,
        until: i64,
    ) -> Result<Self> {
        Ok(Self {
            db,
            dsp,
            sender,
            automation,
            until,
            teams: sender.workspaces(db, dsp)?,
        })
    }

    pub fn settings(&self, person: &Recipient) -> &Destination {
        let options = &self.automation.options;
        options
            .overrides
            .iter()
            .find(|o| Some(&o.code) == person.code.as_ref())
            .map_or(&options.delivery, |o| &o.delivery)
    }

    /// The channel `person`'s message goes on, and whom it goes to there or why it can't.
    pub fn resolve<'a>(
        &'a self,
        person: &'a Recipient,
    ) -> (Channel, std::result::Result<Target<'a>, &'static str>) {
        let d = self.settings(person);
        let sms = || {
            let (contact, number) = person.sms.selected(&d.number)?;
            Ok(Target::Sms(contact, number))
        };
        if d.method == Method::Sms {
            return (Channel::Sms, sms());
        }
        match self.account(person, d) {
            Ok(Some((team, account))) => (Channel::Slack, Ok(Target::Slack(team, account))),
            Ok(None) if d.method == Method::Fallback && d.account.is_empty() => {
                (Channel::Fallback, sms())
            }
            Ok(None) => (Channel::Slack, Err("no_account")),
            Err(why) => (Channel::Slack, Err(why)),
        }
    }

    /// The one Slack account of `person` that `d` leads to, if any does.
    fn account<'a>(
        &'a self,
        person: &'a Recipient,
        d: &Destination,
    ) -> std::result::Result<Option<(&'a ChatWorkspace, &'a Contact)>, &'static str> {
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
        let account = matches.next();
        if matches.next().is_some() {
            return Err("ambiguous_account");
        }
        Ok(account.map(|account| (team, account)))
    }

    /// Queues `body` for `person`: the channel it goes on, and why it was refused if it was.
    pub fn ask(&self, person: &Recipient, key: &str, body: &str) -> (Channel, Option<String>) {
        let (channel, target) = self.resolve(person);
        let refused = match target {
            Err(why) => Some(why.into()),
            Ok(target) => self
                .queue(person, target, key, body, None)
                .err()
                .map(|e| e.code.to_string()),
        };
        (channel, refused)
    }

    /// Queues `body` for `person` at the `target` they resolved to.
    pub fn queue(
        &self,
        person: &Recipient,
        target: Target<'_>,
        key: &str,
        body: &str,
        audit: Option<&dyn Fn() -> Result<()>>,
    ) -> Result<()> {
        let d = self.settings(person);
        let to = match target {
            Target::Slack(team, account) => To::Slack {
                name: d.sender.trim(),
                team: &team.id,
                user: &account.id,
            },
            Target::Sms(_, number) => To::Sms {
                name: &self.automation.name,
                from: &d.phone,
                number,
            },
        };
        let message = Message {
            key,
            automation: &self.automation.id,
            body,
            until: self.until,
        };
        queue(self.db, self.dsp, self.sender, to, message, audit)
    }
}
