//! Run now reads the current schedule before review. A review is scoped to one
//! manager, DSP and automation. The confirmation carries employee codes, never addresses.
use super::{
    audience::{self, Audience, Period, Recipient},
    delivery::{Delivery, Target},
    runs::{self, SEND_WITHIN_MS},
    storage::{Automation, AutomationsStore, SENT, Text},
    templates,
};
use crate::api::types::{RunRecipient, RunReview};
use dispatch_communications_contract::{self as messages, Phone};
use dispatch_core::{
    Error, Result,
    db::{Db, Store, migrations::add_column, now},
    ensure,
    foundation::{clock, crypto, validate as v},
    server::http::{
        input::{Input, Reply},
        route::Member,
    },
};
use rusqlite::params;
use serde_json::json;
use std::collections::HashSet;

const LIFETIME: i64 = 15 * 60 * 1000;
const CHANGED: &str = "automations_review_changed";

pub(crate) fn migrate(db: &Db) -> Result<()> {
    add_column(db, "automations_runs", "manual_by", "TEXT")?;
    db.exec(
        "CREATE TABLE IF NOT EXISTS automations_reviews (
        automation_id TEXT NOT NULL REFERENCES automations(id) ON DELETE CASCADE,
        actor TEXT NOT NULL, ticket TEXT NOT NULL, requested_at INTEGER NOT NULL,
        PRIMARY KEY(automation_id,actor))",
        [],
    )?;
    Ok(())
}

fn available(db: &Store, dsp: &str, a: &Automation, at: i64) -> Result<jiff::civil::Date> {
    templates::covers(&a.template)?;
    let day = clock::day(&runs::zone(db, dsp)?, at);
    ensure(
        db.automation_run_on(dsp, &a.id, &day.to_string())?
            .is_none()
            && (!templates::weekly(&a.template) || !runs::weekly_claimed(db, dsp, &a.id, day)?),
        "automations_already_run",
        409,
    )?;
    Ok(day)
}

pub(crate) fn prepare(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    let dsp = c.dsp_id();
    let a = db.automation(dsp, input.param("id"))?;
    let at = now();
    available(db, dsp, &a, at)?;
    let reader = dispatch_shifts_contract::for_dsp(db, dsp)?
        .ok_or_else(|| Error::new("schedules_off", 409))?;
    let ticket = crypto::id("review")?;
    reader.read_again(db, dsp, &ticket)?;
    let tenant = db.dsp(dsp)?;
    tenant.exec(
        "DELETE FROM automations_reviews WHERE requested_at<?",
        [at - LIFETIME],
    )?;
    tenant.exec(
        "INSERT INTO automations_reviews (automation_id,actor,ticket,requested_at)
        VALUES (?,?,?,?) ON CONFLICT(automation_id,actor) DO UPDATE SET
        ticket=excluded.ticket,requested_at=excluded.requested_at",
        params![a.id, c.actor(), ticket, at],
    )?;
    Reply::of(&json!({"ticket":ticket}))
}

fn recipient(delivery: &Delivery, phones: &[Phone], p: &Recipient) -> RunRecipient {
    let mut row = RunRecipient {
        code: p.code.clone(),
        name: p.name.clone(),
        body: p.body(&delivery.automation.message),
        channel: "sms".into(),
        sender: String::new(),
        destination: String::new(),
        address: String::new(),
        offline: false,
        skipped: None,
    };
    let d = delivery.settings(p);
    match delivery.resolve(p, &mut row.channel) {
        Err(reason) => row.skipped = Some(reason.into()),
        Ok(Target::Slack(team, account)) => {
            row.sender = d.sender.trim().into();
            row.destination = format!("{} · {}", team.name, account.label);
            row.address = format!("{}:{}", team.id, account.id);
        }
        Ok(Target::Sms(contact, number)) => {
            row.destination = contact.label.clone();
            row.address = number.to_string();
            if let Some(phone) = phones.iter().find(|p| p.id == d.phone) {
                row.sender = format!("{} · {}", phone.name, phone.number);
                row.offline = !phone.online;
            } else {
                row.skipped = Some("no_phone".into());
            }
        }
    }
    if row.body.chars().count() > messages::MOST_BODY || row.body.trim().is_empty() {
        row.skipped = Some("invalid_message".into());
    }
    row
}

struct Plan<'a> {
    review: RunReview,
    audience: Audience,
    delivery: Delivery<'a>,
    day: String,
}

fn plan<'a>(
    db: &'a Store,
    c: &'a Member,
    a: &'a Automation,
    ticket: &str,
    at: i64,
) -> Result<Option<Plan<'a>>> {
    let dsp = c.dsp_id();
    let day = available(db, dsp, a, at)?;
    let (since,)=db.dsp(dsp)?.one_as::<(i64,)>(
        "SELECT requested_at FROM automations_reviews WHERE automation_id=? AND actor=? AND ticket=?",
        params![a.id,c.actor(),ticket])?.ok_or_else(||Error::new(CHANGED,409))?;
    ensure(
        (since..=since + LIFETIME).contains(&at) && day == clock::day(&runs::zone(db, dsp)?, since),
        CHANGED,
        409,
    )?;
    let period = Period::of(day, templates::covers(&a.template)?);
    let Some(audience) = audience::scheduled(db, c.state, dsp, period, a.backups, &a.options)?
        .filter(|audience| audience.read_at >= since)
    else {
        return Ok(None);
    };
    ensure(!audience.incomplete, "automations_incomplete", 409)?;
    let sender =
        messages::for_dsp(db, dsp)?.ok_or_else(|| Error::new("automations_phone_off", 409))?;
    let delivery = Delivery {
        db,
        dsp,
        sender,
        automation: a,
        until: at + SEND_WITHIN_MS,
        teams: sender.workspaces(db, dsp)?,
    };
    let phones = sender.phones(db, dsp)?;
    let people: Vec<_> = audience
        .people
        .iter()
        .map(|p| recipient(&delivery, &phones, p))
        .collect();
    // Compare both the masked display and the underlying addresses on confirmation.
    let addresses: Vec<_> = people.iter().map(|p| &p.address).collect();
    // The client gets a revision but never the raw addresses or an unkeyed digest of them.
    let snapshot = serde_json::to_string(&(
        "automations:review",
        dsp,
        &a.id,
        ticket,
        &a.options,
        &a.message,
        a.backups,
        &a.send_at,
        a.enabled,
        &people,
        addresses,
    ))?;
    let revision = crypto::hex(&crypto::hmac(&db.key, &snapshot));
    let review = RunReview {
        revision,
        day: period.first.to_string(),
        end: period.last.to_string(),
        people,
    };
    Ok(Some(Plan {
        review,
        audience,
        delivery,
        day: day.to_string(),
    }))
}

pub(crate) fn review(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let ticket = v::text(&input.query, "ticket", 1, 64)?;
    let a = db.automation(c.dsp_id(), input.param("id"))?;
    Reply::of(&plan(db, c, &a, ticket, now())?.map(|p| p.review))
}

pub(crate) fn confirm(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["ticket", "revision", "selected"])?;
    let ticket = v::text(&input.body, "ticket", 1, 64)?;
    let revision = v::text(&input.body, "revision", 64, 64)?;
    let selected: Vec<String> = serde_json::from_value(input.body["selected"].clone())
        .map_err(|_| Error::new("invalid_input", 400))?;
    let dsp = c.dsp_id();
    let a = db.automation(dsp, input.param("id"))?;
    let at = now();
    let plan = plan(db, c, &a, ticket, at)?.ok_or_else(|| Error::new(CHANGED, 409))?;
    ensure(crypto::equal(&plan.review.revision, revision), CHANGED, 409)?;
    let codes: HashSet<_> = selected.iter().collect();
    let included = |p: &RunRecipient| {
        p.skipped.is_none() && p.code.as_ref().is_some_and(|code| codes.contains(code))
    };
    ensure(
        !codes.is_empty()
            && codes.len() == selected.len()
            && plan.review.people.iter().filter(|p| included(p)).count() == codes.len(),
        "invalid_input",
        400,
    )?;
    // An early manual run takes the regular slot. Queue and claim it in one write;
    // there is never a pending automatic run that can pick up unchecked drivers.
    let tenant = db.dsp(dsp)?;
    let run = tenant.transaction(|| {
        let run = db.start_automation_run(dsp, &a.id, &plan.day, at)?;
        tenant.exec(
            "UPDATE automations_runs SET manual_by=? WHERE id=?",
            params![c.auth.user.name(), run.id],
        )?;
        for (index, (row, person)) in plan
            .review
            .people
            .iter()
            .zip(&plan.audience.people)
            .enumerate()
        {
            if !included(row) && row.skipped.is_none() {
                continue;
            }
            let mut text = Text {
                key: format!("{}_{index}", run.id),
                run_id: run.id.clone(),
                name: row.name.clone(),
                body: row.body.clone(),
                channel: row.channel.clone(),
                left_out: row.skipped.clone(),
            };
            if text.left_out.is_none() {
                ensure(
                    plan.delivery.ask(person, &mut text).is_none(),
                    "automations_queue_failed",
                    409,
                )?;
            }
            db.add_automation_text(dsp, &text)?;
        }
        db.finish_automation_run(dsp, &run.id, SENT, None, at)?;
        tenant.exec(
            "DELETE FROM automations_reviews WHERE automation_id=?",
            [&a.id],
        )?;
        Ok(run.id)
    })?;
    db.audit_with(
        Some(c.actor()),
        Some(dsp),
        "automations.run_sent",
        &format!("{} ({} selected)", a.name, codes.len()),
        Some(&a.id),
        &[],
    )?;
    Reply::of(&json!({"run":run}))
}
