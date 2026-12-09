//! Automations's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use crate::backend::{
    DOMAIN, audience, reading, runs,
    storage::{AutomationsStore, Written},
    templates::{MOST_MESSAGE, minutes, template},
};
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
        write("/api/dsp/automations", MANAGE, add).changes(DOMAIN),
        write("/api/dsp/automations/test", MANAGE, test).changes(DOMAIN),
        write("/api/dsp/automations/{id}/save", MANAGE, save).changes(DOMAIN),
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
fn written(db: &Store, dsp: &str, body: &Value, name: &str) -> Result<Written> {
    let send_at = v::text(body, "sendAt", 5, 5)?.to_owned();
    minutes(&send_at)?;
    let (enabled, phone) = (v::boolean(body, "enabled")?, v::text(body, "phone", 0, 64)?);
    let connected = || {
        Ok(reading::phones(db, dsp)?
            .iter()
            .any(|each| each.id == phone))
    };
    ensure(!enabled || connected()?, "automations_no_phone", 409)?;
    Ok(Written {
        name: name.to_owned(),
        enabled,
        send_at,
        backups: v::boolean(body, "backups")?,
        phone: phone.to_owned(),
        message: message(body)?,
    })
}

fn overview(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&reading::overview(db, c.dsp_id())?)
}

fn preview(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let message = input.query["message"].as_str().unwrap_or_default();
    ensure(
        message.chars().count() <= MOST_MESSAGE,
        "invalid_input",
        400,
    )?;
    let backups = input.query["backups"].as_str() == Some("1");
    Reply::of(&reading::preview(
        db,
        c.state,
        c.dsp_id(),
        message,
        backups,
    )?)
}

fn history(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    Reply::of(&reading::history(db, c.dsp_id(), input.param("id"))?)
}

fn add(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &[
            "template", "enabled", "sendAt", "backups", "phone", "message",
        ],
    )?;
    let template = template(v::text(&input.body, "template", 1, 40)?)?;
    let dsp = c.dsp_id();
    let written = written(db, dsp, &input.body, template.name)?;
    let kept = db.add_automation(dsp, template.id, &written, c.actor(), now())?;
    c.audit(db, "automations.added", &kept.name)?;
    Reply::of_status(&reading::shown(db, dsp, kept, None)?, 201)
}

fn save(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &["enabled", "sendAt", "backups", "phone", "message"],
    )?;
    let (dsp, id) = (c.dsp_id(), input.param("id"));
    let before = db.automation(dsp, id)?;
    let written = written(db, dsp, &input.body, &before.name)?;
    let kept = db.change_automation(dsp, id, &written, now())?;
    let stands = |each: &crate::backend::storage::Automation| {
        (
            each.send_at.clone(),
            each.backups,
            each.phone.clone(),
            each.message.clone(),
        )
    };
    let changed = stands(&before) != stands(&kept);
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

/// Sends the message from the phone chosen to one number now, written as it would read to the first person scheduled
/// tomorrow, else to the sample.
fn test(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(
        &input.body,
        &["template", "message", "backups", "phone", "to"],
    )?;
    let template = template(v::text(&input.body, "template", 1, 40)?)?;
    let (message, to) = (message(&input.body)?, v::text(&input.body, "to", 1, 40)?);
    let dsp = c.dsp_id();
    let day = reading::tomorrow(db, dsp)?;
    let backups = v::boolean(&input.body, "backups")?;
    let words = audience::scheduled(db, c.state, dsp, day, backups)?
        .and_then(|audience| audience.people.into_iter().next())
        .map_or_else(reading::sample, |person| person.words);
    let from = v::text(&input.body, "phone", 1, 64)?;
    runs::test(db, dsp, template.name, &message, &words, (from, to))?;
    c.audit(db, "automations.test_sent", template.name)?;
    Ok(Reply::ok())
}
