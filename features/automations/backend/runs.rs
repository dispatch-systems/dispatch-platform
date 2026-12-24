//! Running automations: each one that's on runs once a day, at its time in the DSP's own time.
//! A run first has Schedules read the schedule again, so it writes to whoever is on it now, then
//! asks Dispatch Phone for a text to each of them, from the phone the automation names; one that
//! can't is skipped, and says why.
use super::{
    DOMAIN,
    audience::Period,
    audience::{self, Audience},
    delivery::{self, Delivery, Message, To},
    storage::{Automation, AutomationsStore, Run, SENT, SKIPPED, Text},
    templates::{self, minutes},
};
use crate::api::types::Channel;
use dispatch_communications_contract::{self as texts, Unready};
use dispatch_core::{
    Error, Result, State,
    accounts::Context,
    db::{Store, now},
    ensure,
    foundation::{clock, crypto, observability},
    manifest::{Maintenance, Upkeep, people},
};
use dispatch_shifts_contract as shifts;
use jiff::{ToSpan, civil::Date, tz::TimeZone};
use serde_json::json;
use std::{sync::Arc, time::Duration};

/// Running what's due, every minute.
pub const MAINTENANCE: Maintenance = Maintenance {
    every: Duration::from_secs(60),
    run: pass,
};
/// How long after its time a run may still start, in milliseconds: one found later, as after
/// the server was down, is skipped as missed rather than sent late.
const LATEST_START_MS: i64 = 30 * 60 * 1000;
/// How long a run waits for Schedules to read the schedule again, in milliseconds.
const READ_WAIT_MS: i64 = 15 * 60 * 1000;
/// How long Dispatch Phone has to hand a run's texts to a phone, in milliseconds.
pub(super) const SEND_WITHIN_MS: i64 = 2 * 60 * 60 * 1000;
/// How long it has for a test's.
pub(super) const TEST_WITHIN_MS: i64 = 10 * 60 * 1000;

/// When the automation sends on `day` in `zone`, in milliseconds: an hour on where the clocks
/// skip its time that day.
pub fn sends_at(zone: &TimeZone, day: Date, send_at: &str) -> Result<i64> {
    let minute = minutes(send_at)?;
    let local = day.at(0, 0, 0, 0) + minute.minutes();
    clock::instant(zone, local)
        .or_else(|| clock::instant(zone, local + 1.hour()))
        .ok_or_else(|| Error::new("invalid_input", 400))
}
/// The day after `day`: refused as `invalid_date` past the calendar's end.
pub fn day_after(day: Date) -> Result<Date> {
    day.tomorrow().map_err(|_| Error::new("invalid_date", 400))
}
/// The DSP's own timezone.
pub fn zone(db: &Store, dsp: &str) -> Result<TimeZone> {
    clock::zone(&db.find_dsp(dsp)?.timezone)
}

/// Whether the automation sends on `day`: never, for one of a template this version doesn't know.
pub fn on_day(a: &Automation, day: Date) -> bool {
    templates::covers(&a.template).is_ok_and(|covers| {
        !covers.weekly() || day.weekday().to_sunday_zero_offset() == a.options.weekday as i8
    })
}
/// A change of weekday must not send a second copy for this same Sunday–Saturday week.
pub fn weekly_claimed(db: &Store, dsp: &str, id: &str, day: Date) -> Result<bool> {
    let start = day - i64::from(day.weekday().to_sunday_zero_offset()).days();
    Ok(db.automation_runs(dsp, id, 7)?.iter().any(|run| {
        matches!(run.status.as_str(), SENT | super::storage::READING)
            && run.day >= start.to_string()
            && run.day <= day.to_string()
    }))
}
/// What's owed of a DSP's at some moment.
struct Owed {
    /// The day it is there.
    today: Date,
    /// Each automation whose time today has come since it stood as it is, with no run today,
    /// with that time.
    due: Vec<(Automation, i64)>,
    /// The runs that were reading the schedule and now can go on, or can't any more.
    reading: Vec<Run>,
}
/// What a run reading the schedule comes to at some moment.
enum Next {
    Waits,
    Sends(Period),
    Skipped(&'static str),
}
/// What comes of `run`, reading the schedule for `automation`, at `at`: it sends once Schedules
/// has read its days since it started, and is skipped once it has waited too long for that, or
/// its automation was switched off or moved meanwhile.
fn next(db: &Store, dsp: &str, automation: &Automation, run: &Run, at: i64) -> Result<Next> {
    if !automation.enabled {
        return Ok(Next::Skipped("turned_off"));
    }
    let day = clock::date(&run.day)?;
    if automation.since > run.started_at || !on_day(automation, day) {
        return Ok(Next::Skipped("rescheduled"));
    }
    let period = Period::of(day, templates::covers(&automation.template)?);
    Ok(match audience::read_at(db, dsp, period)? {
        Some(read) if read >= run.started_at => Next::Sends(period),
        _ if at - run.started_at > READ_WAIT_MS => Next::Skipped("schedule_not_read"),
        _ => Next::Waits,
    })
}
/// What's owed of the DSP's at `at`.
fn owed(db: &Store, dsp: &str, at: i64) -> Result<Owed> {
    let zone = zone(db, dsp)?;
    let today = clock::day(&zone, at);
    let mut due = Vec::new();
    for automation in db.automations(dsp)? {
        if !automation.enabled || !on_day(&automation, today) {
            continue;
        }
        let time = sends_at(&zone, today, &automation.send_at)?;
        let ran = || db.automation_run_on(dsp, &automation.id, &today.to_string());
        if (automation.since..=at).contains(&time)
            && ran()?.is_none()
            && (!templates::weekly(&automation.template)
                || !weekly_claimed(db, dsp, &automation.id, today)?)
        {
            due.push((automation, time));
        }
    }
    let mut reading = db.reading_automation_runs(dsp)?;
    // One that can't be read is owed: `carry_on` says what's wrong with it.
    reading.retain(|run| {
        !matches!(
            db.automation(dsp, &run.automation_id)
                .and_then(|automation| next(db, dsp, &automation, run, at)),
            Ok(Next::Waits)
        )
    });
    Ok(Owed {
        today,
        due,
        reading,
    })
}

/// Ends `run` as skipped for `reason`, and logs it.
fn skip(db: &Store, dsp: &str, automation: &Automation, run: &Run, reason: &str) -> Result<()> {
    db.finish_automation_run(dsp, &run.id, SKIPPED, Some(reason), now())?;
    let why = [("reason", None, Some(reason.to_owned()))];
    db.audit_with(
        None,
        Some(dsp),
        "automations.run_skipped",
        &automation.name,
        Some(&automation.id),
        &why,
    )
}

/// Starts the automation's run of `today`, due at `time`: skipped if found too late, or while
/// Schedules or Dispatch Phone can't do their part; else Schedules reads the schedule again.
fn start(
    db: &Store,
    dsp: &str,
    automation: &Automation,
    today: Date,
    time: i64,
    at: i64,
) -> Result<()> {
    let run = db.start_automation_run(dsp, &automation.id, &today.to_string(), at)?;
    let unable = if at - time > LATEST_START_MS {
        Some("missed".to_owned())
    } else {
        match (shifts::for_dsp(db, dsp)?, texts::for_dsp(db, dsp)?) {
            (None, _) => Some("schedules_off".to_owned()),
            (_, None) => Some("phone_off".to_owned()),
            (Some(reader), Some(sender)) => {
                // A phone only offline is waited for: its texts have `SEND_WITHIN_MS` to go.
                if automation.options.delivery.method == crate::api::types::Method::Sms
                    && automation.options.overrides.is_empty()
                    && sender.unready(db, dsp, &automation.phone)? == Some(Unready::NoPhone)
                {
                    Some("no_phone".to_owned())
                } else {
                    let asked = reader.read_again(db, dsp, &run.id);
                    asked.err().map(|error| error.code.to_string())
                }
            }
        }
    };
    match unable {
        Some(reason) => skip(db, dsp, automation, &run, &reason),
        None => Ok(()),
    }
}

/// Carries on the run `run`, reading the schedule, as `next` says.
fn carry_on(db: &Store, state: &State, dsp: &str, run: &Run, at: i64) -> Result<()> {
    let automation = db.automation(dsp, &run.automation_id)?;
    let period = match next(db, dsp, &automation, run, at)? {
        Next::Waits => return Ok(()),
        Next::Skipped(reason) => return skip(db, dsp, &automation, run, reason),
        Next::Sends(period) => period,
    };
    let audience = audience::scheduled(
        db,
        state,
        dsp,
        period,
        run.started_at,
        automation.backups,
        &automation.options,
    )?;
    match audience {
        Some(audience) if audience.incomplete => skip(db, dsp, &automation, run, "incomplete"),
        Some(audience) => send(db, dsp, &automation, run, audience, at),
        None => Ok(()),
    }
}

/// Asks Dispatch Phone for the run's text to each of `audience`, keeping whom it wrote to and
/// whom it couldn't, and ends it as sent.
fn send(
    db: &Store,
    dsp: &str,
    automation: &Automation,
    run: &Run,
    audience: Audience,
    at: i64,
) -> Result<()> {
    let Some(sender) = texts::for_dsp(db, dsp)? else {
        return skip(db, dsp, automation, run, "phone_off");
    };
    // All of it or none: a run cut short is sent whole on the next pass, to whoever is scheduled
    // then, with no text of the first try kept or asked for.
    let delivery = Delivery::new(db, dsp, sender, automation, at + SEND_WITHIN_MS)?;
    let asked = db.dsp(dsp)?.transaction(|| {
        let mut asked = 0;
        for (index, person) in audience.people.iter().enumerate() {
            let key = format!("{}_{index}", run.id);
            let body = person.body(&automation.message);
            let (channel, left_out) = delivery.ask(person, &key, &body);
            asked += usize::from(left_out.is_none());
            let text = Text {
                key,
                run_id: run.id.clone(),
                name: person.name.clone(),
                body,
                channel,
                left_out,
            };
            db.add_automation_text(dsp, &text)?;
        }
        db.finish_automation_run(dsp, &run.id, SENT, None, at)?;
        Ok(asked)
    })?;
    let detail = format!("{} ({asked} of {})", automation.name, audience.people.len());
    db.audit_with(
        None,
        Some(dsp),
        "automations.run_sent",
        &detail,
        Some(&automation.id),
        &[],
    )
}

/// Does what's owed of the DSP's at `at`.
fn tick(db: &Store, state: &State, dsp: &str, at: i64) -> Result<()> {
    let Owed {
        today,
        due,
        reading,
    } = owed(db, dsp, at)?;
    for (automation, time) in &due {
        start(db, dsp, automation, today, *time, at)?;
    }
    // One run that can't carry on holds no other back: each is tried, and the first failure told.
    let mut failed = Ok(());
    for run in &reading {
        let carried = carry_on(db, state, dsp, run, at);
        failed = failed.and(carried);
    }
    failed
}

/// Does what's owed of the DSP's at `at`, writing only when something is.
pub(crate) async fn running(state: &Arc<State>, dsp: &str, at: i64) -> Result<()> {
    let (of, shared) = (dsp.to_owned(), state.clone());
    let read = state.read(move |db| {
        let owed = owed(db, &of, at)?;
        if !owed.reading.is_empty() {
            // Who everyone is, kept once read here, is most of what sending reads, and a write
            // holds up every page while it reads. The run that needs it says when it can't be.
            let _ = people::everyone(db, &shared, &of);
        }
        Ok(owed)
    });
    let owed = read.await?;
    if owed.due.is_empty() && owed.reading.is_empty() {
        return Ok(());
    }
    let (of, shared) = (dsp.to_owned(), state.clone());
    state
        .run_serving(dsp, DOMAIN, move |db| tick(db, &shared, &of, at))
        .await
}

// Upkeep already runs once per minute. A tick just under 60 seconds after
// the previous one still needs to service the queue.
fn pass(state: Arc<State>, _: bool) -> Upkeep {
    Box::pin(async move {
        let failed = |dsp: Option<&str>, error: &Error| {
            observability::event(
                "error",
                "automations_run_failed",
                json!({"dspId":dsp,"error":error.code}),
            );
        };
        let on = state.read(|db| {
            let mut on = Vec::new();
            for dsp in db.served_ids()? {
                if db.feature_enabled(&dsp, "automations")? {
                    on.push(dsp);
                }
            }
            Ok(on)
        });
        let dsps = match on.await {
            Ok(dsps) => dsps,
            Err(error) => return failed(None, &error),
        };
        for dsp in dsps {
            if let Err(error) = running(&state, &dsp, now()).await {
                failed(Some(&dsp), &error);
            }
        }
    })
}

/// Sends `body` now to `to` alone, as a test of the automation called `name`. A message the
/// member `c` writes to someone they choose is theirs to send only if they may send one from
/// there themselves: refused as `automations_test_refused` otherwise, as `automations_phone_off`
/// while Dispatch Phone is off for the DSP, as `automations_no_phone` unless a text is from one
/// of its connected phones, and as `automations_no_workspace` unless a private message is to a
/// member of one of its workspaces.
pub(crate) fn test(db: &Store, c: &Context, name: &str, body: &str, to: To<'_>) -> Result<()> {
    let dsp = c.dsp.id.as_str();
    let sender =
        texts::for_dsp(db, dsp)?.ok_or_else(|| Error::new("automations_phone_off", 409))?;
    let channel = match to {
        To::Sms { from, .. } => {
            ensure(
                sender.phones(db, dsp)?.iter().any(|phone| phone.id == from),
                "automations_no_phone",
                409,
            )?;
            ensure(
                sender.may_text(db, c, from)?,
                "automations_test_refused",
                403,
            )?;
            Channel::Sms
        }
        To::Slack { team, user, .. } => {
            ensure(sender.may_chat(c), "automations_test_refused", 403)?;
            ensure(
                sender
                    .workspaces(db, dsp)?
                    .iter()
                    .any(|w| w.id == team && w.members.iter().any(|m| m.id == user)),
                "automations_no_workspace",
                409,
            )?;
            Channel::Slack
        }
    };
    let message = Message {
        key: &crypto::id("test")?,
        automation: "test",
        body,
        until: now() + TEST_WITHIN_MS,
    };
    delivery::queue(db, dsp, sender, to, message, None)?;
    record_test(db, c, name, channel)
}

/// A test records its channel only. The queue owns the address and message.
pub(super) fn record_test(db: &Store, c: &Context, name: &str, channel: Channel) -> Result<()> {
    let label = match channel {
        Channel::Slack => "Slack",
        Channel::Sms | Channel::Fallback => "SMS",
    };
    db.audit_with(
        Some(c.actor()),
        Some(&c.dsp.id),
        "automations.test_sent",
        name,
        None,
        &[("channel", None, Some(label.into()))],
    )
}

#[cfg(test)]
#[path = "../tests/backend/runs.rs"]
mod tests;
