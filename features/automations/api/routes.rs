//! Automations's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use crate::backend::{
    DOMAIN, manual, reading, runs,
    storage::{Automation, AutomationsStore, Written},
    templates::{MOST_MESSAGE, minutes, template},
};
use dispatch_communications_contract::{self as texts, ChatAsked, Request};
use dispatch_core::{
    Result,
    db::{Store, now},
    ensure,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Member, Route, read, write},
    },
};
use serde_json::Value;

const VIEW: Dsp = Dsp("automations.view");
const MANAGE: Dsp = Dsp("automations.manage");

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/automations", VIEW, overview),
        read("/api/dsp/automations/preview", VIEW, preview),
        read("/api/dsp/automations/{id}/runs", VIEW, history),
        read("/api/dsp/automations/{id}/runs/{run}", VIEW, run),
        write("/api/dsp/automations", MANAGE, add).changes(DOMAIN),
        write("/api/dsp/automations/test", MANAGE, test).changes(DOMAIN),
        write("/api/dsp/automations/test/employee", MANAGE, employee_test).changes(DOMAIN),
        write("/api/dsp/automations/{id}/prepare", MANAGE, manual::prepare).changes(DOMAIN),
        read("/api/dsp/automations/{id}/review", MANAGE, manual::review),
        write("/api/dsp/automations/{id}/run", MANAGE, manual::confirm).changes(DOMAIN),
        write("/api/dsp/automations/{id}/save", MANAGE, save).changes(DOMAIN),
        write("/api/dsp/automations/{id}/switch", MANAGE, switch).changes(DOMAIN),
        write("/api/dsp/automations/{id}/delete", MANAGE, delete).changes(DOMAIN),
    ]
}

/// A message as written: 1 to `MOST_MESSAGE` characters, refused as `invalid_input` otherwise.
fn message(body: &Value) -> Result<String> {
    let message = v::text(body, "message", 1, MOST_MESSAGE)?.trim().to_owned();
    ensure(!message.is_empty(), "invalid_input", 400)?;
    Ok(message)
}
/// What a body sets of the automation called `name`: one switched on names one of the DSP's
/// connected phones, refused as `automations_no_phone` otherwise. One off may name none yet, or
/// one removed since.
fn written(db: &Store, c: &Member, body: &Value, name: &str) -> Result<Written> {
    let send_at = v::text(body, "sendAt", 0, 5)?.to_owned();
    if !send_at.is_empty() {
        minutes(&send_at)?;
    }
    let (enabled, phone) = (v::boolean(body, "enabled")?, v::text(body, "phone", 0, 64)?);
    ensure(!enabled || !send_at.is_empty(), "invalid_input", 400)?;
    let mut options: super::types::Options = match body.get("options") {
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|_| dispatch_core::Error::new("invalid_input", 400))?,
        None => Default::default(),
    };
    options.delivery.phone = phone.to_owned();
    crate::backend::delivery::validate(db, c.dsp_id(), &options, enabled || send_at.is_empty())?;
    Ok(Written {
        options,
        name: name.to_owned(),
        enabled,
        send_at,
        backups: v::boolean(body, "backups")?,
        phone: phone.to_owned(),
        message: message(body)?,
    })
}

fn overview(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&reading::overview(db, c)?)
}

fn preview(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let message = input.query["message"].as_str().unwrap_or_default();
    ensure(
        message.chars().count() <= MOST_MESSAGE,
        "invalid_input",
        400,
    )?;
    if input.query["sample"].as_str() == Some("1") {
        return Reply::of(
            &serde_json::json!({"example":crate::backend::templates::written(message,&reading::sample())}),
        );
    }
    let backups = input.query["backups"].as_str() == Some("1");
    let weekday = input.query["weekday"]
        .as_str()
        .unwrap_or("5")
        .parse::<u8>()
        .map_err(|_| dispatch_core::Error::new("invalid_input", 400))?;
    ensure(weekday < 7, "invalid_input", 400)?;
    Reply::of(&reading::preview(
        db,
        c.state,
        c.dsp_id(),
        message,
        backups,
        reading::Timing {
            template: input.query["template"].as_str().unwrap_or_default(),
            id: input.query["id"].as_str().unwrap_or_default(),
            send_at: input.query["sendAt"].as_str().unwrap_or_default(),
            weekday,
        },
        &super::types::Options {
            names: input.query["names"].as_str() == Some("1"),
            days_off: input.query["daysOff"].as_str() == Some("1"),
            ..Default::default()
        },
    )?)
}

fn history(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    Reply::of(&reading::history(db, c.dsp_id(), input.param("id"))?)
}

fn run(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let (automation, run) = (input.param("id"), input.param("run"));
    Reply::of(&reading::run(db, c.dsp_id(), automation, run)?)
}

fn add(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &[
            "template", "enabled", "sendAt", "backups", "phone", "message", "options",
        ],
    )?;
    let template = template(v::text(&input.body, "template", 1, 40)?)?;
    let dsp = c.dsp_id();
    let written = written(db, c, &input.body, template.name)?;
    let kept = db.add_automation(dsp, template.id, &written, c.actor(), now())?;
    c.audit(db, "automations.added", &kept.name)?;
    Reply::of_status(&reading::shown(db, dsp, kept, None)?, 201)
}

fn save(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &[
            "enabled", "sendAt", "backups", "phone", "message", "options",
        ],
    )?;
    let (dsp, id) = (c.dsp_id(), input.param("id"));
    let before = db.automation(dsp, id)?;
    // An editor loaded before this version cannot safely overwrite delivery settings.
    ensure(
        input.body.get("options").is_some()
            || (!crate::backend::templates::weekly(&before.template)
                && before.options.overrides.is_empty()
                && before.options.delivery.method == super::types::Method::Sms),
        "invalid_input",
        400,
    )?;
    let written = written(db, c, &input.body, &before.name)?;
    change(db, c, &before, &written)
}

/// Turns it on or off, and leaves the rest as it is saved: one switched on needs a time, and
/// somewhere to send from, as one saved on does.
fn switch(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["enabled"])?;
    let enabled = v::boolean(&input.body, "enabled")?;
    let before = db.automation(c.dsp_id(), input.param("id"))?;
    ensure(!enabled || !before.send_at.is_empty(), "invalid_input", 400)?;
    crate::backend::delivery::validate(db, c.dsp_id(), &before.options, enabled)?;
    let kept = before.clone();
    let written = Written {
        name: kept.name,
        enabled,
        send_at: kept.send_at,
        backups: kept.backups,
        phone: kept.phone,
        message: kept.message,
        options: kept.options,
    };
    change(db, c, &before, &written)
}

/// Keeps `before` as `written`, records what that changed, and answers with it as it is now.
fn change(db: &Store, c: &Member, before: &Automation, written: &Written) -> Result<Reply> {
    let (dsp, id) = (c.dsp_id(), before.id.as_str());
    let kept = db.change_automation(dsp, id, written, now())?;
    let stands = |each: &Automation| {
        (
            each.send_at.clone(),
            each.backups,
            each.phone.clone(),
            each.message.clone(),
            each.options.clone(),
        )
    };
    let changed = stands(before) != stands(&kept);
    if changed {
        c.audit(db, "automations.changed", &kept.name)?;
    }
    match (before.enabled, kept.enabled) {
        (false, true) => c.audit(db, "automations.turned_on", &kept.name)?,
        (true, false) => c.audit(db, "automations.turned_off", &kept.name)?,
        _ => {}
    }
    let runs = db.automation_runs(dsp, id, 1)?;
    Reply::of(&reading::shown(db, dsp, kept, runs.first())?)
}

fn delete(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let (dsp, id) = (c.dsp_id(), input.param("id"));
    let kept = db.automation(dsp, id)?;
    db.delete_automation(dsp, id)?;
    c.audit(db, "automations.deleted", &kept.name)?;
    Ok(Reply::ok())
}

/// Send the sample to one destination. Audit the channel without recording personal contacts.
fn test(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &["template", "message", "phone", "to", "team", "sender"],
    )?;
    let template = template(v::text(&input.body, "template", 1, 40)?)?;
    let (message, to) = (message(&input.body)?, v::text(&input.body, "to", 1, 40)?);
    let words = reading::sample();
    let channel = if input.body.get("team").is_some() {
        let team = v::text(&input.body, "team", 1, 64)?;
        let name = v::text(&input.body, "sender", 1, 64)?.trim();
        ensure(
            !name.is_empty() && !name.chars().any(char::is_control),
            "invalid_input",
            400,
        )?;
        let sender = texts::for_dsp(db, c.dsp_id())?
            .ok_or_else(|| dispatch_core::Error::new("automations_phone_off", 409))?;
        ensure(sender.may_chat(c), "automations_test_refused", 403)?;
        ensure(
            sender
                .workspaces(db, c.dsp_id())?
                .iter()
                .any(|w| w.id == team && w.members.iter().any(|m| m.id == to)),
            "automations_no_workspace",
            409,
        )?;
        sender.ask(
            db,
            c.dsp_id(),
            Request::Slack(ChatAsked {
                key: &dispatch_core::foundation::crypto::id("test")?,
                automation: "test",
                name,
                team,
                user: to,
                body: &crate::backend::templates::written(&message, &words),
                until: now() + runs::TEST_WITHIN_MS,
            }),
        )?;
        "Slack"
    } else {
        let from = v::text(&input.body, "phone", 1, 64)?;

        runs::test(db, c, template.name, &message, &words, (from, to))?;
        "SMS"
    };
    runs::record_test(db, c, template.name, channel)?;
    Ok(Reply::ok())
}

fn employee_test(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let body = &input.body;
    v::fields(
        body,
        &[
            "id", "template", "message", "sendAt", "backups", "options", "code", "revision",
            "source", "channel", "request",
        ],
    )?;
    let template = template(v::text(body, "template", 1, 40)?)?;
    crate::backend::employee::send(db, c, body, template, message(body)?)?;
    Ok(Reply::ok())
}
