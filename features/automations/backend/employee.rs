//! Test one reviewed schedule message. The client supplies draft settings and a
//! person code. Only the directory can supply the address, and only the published
//! schedule supplies the words. No automation or run is saved.
use super::{
    audience::{self, Period},
    delivery::{self, Delivery, Target},
    reading::Timing,
    runs::{TEST_WITHIN_MS, record_test},
    storage::Automation,
    templates::{Template, WEEKLY},
};
use crate::api::types::Options;
use dispatch_communications_contract as messages;
use dispatch_core::{
    Error, Result,
    db::{Store, now},
    ensure,
    foundation::{crypto, validate as v},
    server::http::route::Member,
};
use serde_json::Value;

const CHANGED: &str = "automations_review_changed";

fn changed() -> Error {
    Error::new(CHANGED, 409)
}

pub(crate) fn send(
    db: &Store,
    c: &Member,
    body: &Value,
    template: &Template,
    message: String,
) -> Result<()> {
    let dsp = c.dsp_id();
    let at = now();
    let code = v::text(body, "code", 1, 128)?;
    let revision = v::text(body, "revision", 64, 64)?;
    let source = v::text(body, "source", 0, 256)?;
    let request = v::text(body, "request", 32, 32)?;
    let options: Options = serde_json::from_value(body["options"].clone())
        .map_err(|_| Error::new("invalid_input", 400))?;
    // The picker passes only this employee's effective settings, including any override.
    ensure(options.overrides.is_empty(), "invalid_input", 400)?;
    delivery::validate(db, dsp, &options, false)?;
    // Daily reminders say "tomorrow" even when today's scheduled slot has passed.
    let weekly = template.id == WEEKLY.id;
    let send_at = v::text(body, "sendAt", 0, 5)?;
    let timing = Timing {
        id: v::text(body, "id", 0, 128)?,
        template: template.id,
        send_at: if weekly { send_at } else { "" },
        weekday: options.weekday,
    };
    let period = Period::after(timing.next(db, dsp, at)?.0, weekly);
    let backups = v::boolean(body, "backups")?;
    let person = audience::scheduled(db, c.state, dsp, period, backups, &options)?
        .filter(|a| !a.incomplete)
        .and_then(|a| {
            a.people
                .into_iter()
                .find(|p| p.code.as_deref() == Some(code))
        })
        .ok_or_else(changed)?;
    let text = person.body(&message);
    ensure(
        crypto::equal(revision, &person.revision(db, dsp, period, &text)?),
        CHANGED,
        409,
    )?;
    ensure(
        !text.trim().is_empty() && text.chars().count() <= messages::MOST_BODY,
        "invalid_input",
        400,
    )?;
    let test = Automation {
        id: "test".into(),
        template: template.id.into(),
        name: template.name.into(),
        enabled: false,
        send_at: String::new(),
        backups,
        phone: options.delivery.phone.clone(),
        message,
        options,
        since: at,
    };
    let sender =
        messages::for_dsp(db, dsp)?.ok_or_else(|| Error::new("automations_phone_off", 409))?;
    let delivery = Delivery {
        db,
        dsp,
        sender,
        automation: &test,
        until: at + TEST_WITHIN_MS,
        teams: sender.workspaces(db, dsp)?,
    };
    let mut channel = String::from("sms");
    let d = &test.options.delivery;
    let target = delivery
        .resolve(&person, &mut channel)
        .map_err(|_| changed())?;
    let label = match &target {
        Target::Slack(team, _) => {
            ensure(team.name == source, CHANGED, 409)?;
            ensure(sender.may_chat(c), "automations_test_refused", 403)?;
            "Slack"
        }
        Target::Sms(_, _) => {
            ensure(
                sender
                    .phones(db, dsp)?
                    .iter()
                    .any(|p| p.id == d.phone && p.number == source),
                CHANGED,
                409,
            )?;
            ensure(
                sender.may_text(db, c, &d.phone)?,
                "automations_test_refused",
                403,
            )?;
            "SMS"
        }
    };
    ensure(
        channel == v::choice(body, "channel", &["slack", "sms", "fallback"])?,
        CHANGED,
        409,
    )?;
    // A retry from the same dialog must not queue the message twice.
    let key = crypto::hex(&crypto::hmac(
        &db.key,
        &serde_json::to_string(&("employee-test", dsp, c.actor(), request, revision, d))?,
    ));
    // Schedule lookups can evict the DSP connection. Start the transaction here so
    // the queue uses this connection and stays invisible until the audit succeeds.
    db.dsp(dsp)?.transaction(|| {
        let inserted = delivery
            .queue(target, d, &key, &text)
            .map_err(|_| Error::new("automations_queue_failed", 409))?;
        if inserted {
            record_test(db, c, template.name, label)?;
        }
        Ok(())
    })
}
