//! Resolve opaque destination choices again at every send, including a resend.
//! No address or phone ID supplied by a browser is handed to a transport.
use dispatch_communications_contract::{
    self as messages, Asked, ChatAsked, Outcome, PRIVATE_DOCUMENT, Request,
};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    db::{Store, now, s},
    ensure,
    foundation::{crypto, validate},
    manifest::people,
    server::mail::templates::{Message, escape},
};
use serde::Serialize;
use serde_json::{Value, json};

pub(super) const EMAIL: &str = "Email";
const SMS: &str = "Text message";
const SLACK: &str = "Slack";

#[derive(Serialize)]
pub(super) struct Destination {
    pub id: String,
    pub channel: &'static str,
    pub label: String,
    pub sender: String,
    pub source: String,
    pub recipient: String,
    #[serde(skip)]
    from: String,
    #[serde(skip)]
    to: String,
}

pub(super) fn choices(
    store: &Store,
    state: &State,
    c: &Context,
    code: &str,
) -> Result<Vec<Destination>> {
    let dsp = &c.dsp.id;
    let everyone = people::everyone(store, state, dsp)?;
    let Some(person) = everyone.person(code) else {
        return Ok(Vec::new());
    };
    let mut list = Vec::new();
    let mut add = |channel: &'static str, from: &str, to: &str, label: String, sender: String| {
        let id = crypto::sign(
            &store.key,
            &format!("conduct:{dsp}:{}:{channel}:{from}:{to}", person.code),
        );
        if !list.iter().any(|d: &Destination| d.id == id) {
            list.push(Destination {
                id,
                channel,
                label,
                sender,
                source: crypto::sign(&store.key, &format!("source:{dsp}:{channel}:{from}")),
                recipient: crypto::sign(
                    &store.key,
                    &format!("recipient:{dsp}:{}:{channel}:{to}", person.code),
                ),
                from: from.into(),
                to: to.into(),
            });
        }
    };
    if store.config.mail_available() {
        for address in &person.emails {
            let Ok(mail) = validate::email(&json!({"email":address}), "email") else {
                continue;
            };
            if everyone.iter().any(|p| {
                p.code != person.code
                    && p.emails
                        .iter()
                        .any(|e| e.trim().eq_ignore_ascii_case(&mail))
            }) {
                continue;
            }
            let Some((local, domain)) = mail.rsplit_once('@') else {
                continue;
            };
            let prefix: String = local.chars().take(2).collect();
            add(
                EMAIL,
                "",
                &mail,
                format!("{prefix}•••@{domain}"),
                String::new(),
            );
        }
    }
    let Some(sender) = messages::for_documents(store, c)? else {
        return Ok(list);
    };
    for phone in sender.shown_phones(store, c)? {
        let status = if phone.online { "" } else { " · Offline" };
        for number in &person.phones {
            let Some(to) = sender.sms_destination(number) else {
                continue;
            };
            if everyone.by_phone(number).len() != 1 {
                continue;
            }
            add(
                SMS,
                &phone.id,
                &to,
                format!("••• ••• {}", ending(&to)),
                format!("{} · {}{status}", phone.name, ending(&phone.number)),
            );
        }
    }
    if sender.may_chat(c) {
        let teams = sender.workspaces(store, dsp)?;
        for account in person
            .ids
            .iter()
            .filter(|(source, _)| source.as_str() == "slack")
            .flat_map(|(_, ids)| ids)
        {
            let Some((team, user)) = account.split_once(':') else {
                continue;
            };
            if let Some(workspace) = teams.iter().find(|t| t.id == team)
                && let Some(member) = workspace.members.iter().find(|m| m.id == user)
            {
                add(
                    SLACK,
                    team,
                    user,
                    format!("{} · {}", member.name, workspace.name),
                    String::new(),
                );
            }
        }
    }
    Ok(list)
}

fn ending(number: &str) -> String {
    let digits: String = number.chars().filter(char::is_ascii_digit).collect();
    digits[digits.len().saturating_sub(4)..].into()
}

pub(super) fn queue(
    store: &Store,
    c: &Context,
    d: &Destination,
    secret: &Value,
    copy: bool,
) -> Result<String> {
    let dsp = &c.dsp.id;
    let code = c
        .dsp
        .code
        .as_deref()
        .ok_or_else(|| Error::new("conduct_unavailable", 409))?;
    let url = format!(
        "{}/#notice/{}",
        store.config.dsp_url(code),
        s(secret, "link")
    );
    let pin = s(secret, "pin");
    let purpose = if copy {
        "a document for you to download"
    } else {
        "a document for you to review"
    };
    let heading = format!("{} has {purpose}.", c.dsp.name);
    let body = format!("{heading}\n{url}\nPIN: {pin}");
    if d.channel == EMAIL {
        return store.email_document(dsp,&d.to,&Message{
            subject:format!("Document from {}",c.dsp.name),
            html:format!("<p>{}</p><p><a href=\"{}\">Open document</a></p><p>PIN: <strong>{pin}</strong></p>",escape(&heading),escape(&url)),
            text:body,
        });
    }
    let sender = messages::for_documents(store, c)?.ok_or_else(unavailable)?;
    let id = crypto::id("document")?;
    let key = &id;
    let automation = PRIVATE_DOCUMENT;
    let name = "Private document";
    // A delivery waiting on an offline device can time out. The invitation never ages out.
    let until = now() + 600_000;
    let request = if d.channel == SMS {
        Request::Sms(Asked {
            key,
            automation,
            name,
            from: &d.from,
            to: &d.to,
            body: &body,
            until,
        })
    } else {
        Request::Slack(ChatAsked {
            key,
            automation,
            name,
            team: &d.from,
            user: &d.to,
            body: &body,
            until,
        })
    };
    ensure(
        sender.ask(store, dsp, request)?,
        "conduct_request_conflict",
        409,
    )?;
    Ok(id)
}
pub(super) fn unavailable() -> Error {
    Error::new("conduct_unavailable", 409)
}

pub(super) fn outcomes(store: &Store, c: &Context, events: &mut [Value]) -> Result<()> {
    let dsp = &c.dsp.id;
    let mut keys = Vec::new();
    for event in &mut *events {
        let Some(key) = event["delivery"].as_str() else {
            continue;
        };
        if event["channel"] == EMAIL {
            let status = store.document_status(dsp, key)?;
            event["status"] = json!(match status.as_deref() {
                Some("pending") => "Queued",
                Some("failed") => "Failed",
                Some("sent") => "Sent",
                _ => "Archived",
            });
        } else {
            keys.push(key.to_owned());
        }
    }
    if !keys.is_empty()
        && let Some(sender) = messages::for_documents(store, c)?
    {
        let states = sender.outcomes(store, dsp, PRIVATE_DOCUMENT, &keys)?;
        for event in events {
            if let Some((_, state)) = states.iter().find(|(key, _)| event["delivery"] == *key) {
                event["status"] = json!(match state {
                    Outcome::Waiting => "Queued",
                    Outcome::Sending => "Sending",
                    Outcome::Sent => "Sent",
                    Outcome::Delivered => "Delivered",
                    Outcome::Failed(reason) if reason == messages::PRIVATE_UNCONFIRMED =>
                        "Unconfirmed",
                    Outcome::Failed(_) => "Failed",
                });
            }
        }
    }
    Ok(())
}
