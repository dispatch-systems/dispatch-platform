//! Running automations: each one that's on runs once a day, at its time in the DSP's own time.
//! A run first has Schedules read the schedule again, so it writes to whoever is on it now, then
//! asks Dispatch Phone for a text to each of them, from the phone the automation names; one that
//! can't is skipped, and says why.
use super::{
    DOMAIN,
    audience::{self, Audience},
    storage::{Automation, AutomationsStore, Run, SENT, SKIPPED, Text},
    templates::{Words, minutes, written},
};
use dispatch_communications_contract::{self as texts, Asked, Unready};
use dispatch_core::{
    Error, Result, State,
    db::{Store, now},
    ensure,
    foundation::{clock, crypto, observability},
    manifest::{Maintenance, Upkeep},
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
const SEND_WITHIN_MS: i64 = 2 * 60 * 60 * 1000;
/// How long it has for a test's.
const TEST_WITHIN_MS: i64 = 10 * 60 * 1000;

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

/// What's owed of a DSP's at some moment.
struct Owed {
    /// The day it is there.
    today: Date,
    /// Each automation whose time today has come since it stood as it is, with no run today,
    /// with that time.
    due: Vec<(Automation, i64)>,
    /// The runs still reading the schedule.
    reading: Vec<Run>,
}
/// What's owed of the DSP's at `at`.
fn owed(db: &Store, dsp: &str, at: i64) -> Result<Owed> {
    let zone = zone(db, dsp)?;
    let today = clock::day(&zone, at);
    let mut due = Vec::new();
    for automation in db.automations(dsp)? {
        if !automation.enabled {
            continue;
        }
        let time = sends_at(&zone, today, &automation.send_at)?;
        let ran = || db.automation_run_on(dsp, &automation.id, &today.to_string());
        if (automation.since..=at).contains(&time) && ran()?.is_none() {
            due.push((automation, time));
        }
    }
    Ok(Owed {
        today,
        due,
        reading: db.reading_automation_runs(dsp)?,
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
                if sender.unready(db, dsp, &automation.phone)? == Some(Unready::NoPhone) {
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

/// Carries on the run `run`, reading the schedule: sent once Schedules has read tomorrow since
/// it started, skipped once it has waited too long for that.
fn carry_on(db: &Store, state: &State, dsp: &str, run: &Run, at: i64) -> Result<()> {
    let automation = db.automation(dsp, &run.automation_id)?;
    let tomorrow = day_after(clock::date(&run.day)?)?;
    let read = audience::scheduled(db, state, dsp, tomorrow, automation.backups)?
        .filter(|audience| audience.read_at >= run.started_at);
    match read {
        Some(audience) => send(db, dsp, &automation, run, audience, at),
        None if at - run.started_at > READ_WAIT_MS => {
            skip(db, dsp, &automation, run, "schedule_not_read")
        }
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
    let mut asked = 0;
    for (index, person) in audience.people.iter().enumerate() {
        let mut text = Text {
            key: format!("{}_{index}", run.id),
            run_id: run.id.clone(),
            name: person.name.clone(),
            body: written(&automation.message, &person.words),
            left_out: None,
        };
        text.left_out = match &person.number {
            None => Some("no_number".to_owned()),
            Some(number) => {
                let ask = Asked {
                    key: &text.key,
                    automation: &automation.id,
                    name: &automation.name,
                    from: &automation.phone,
                    to: number,
                    body: &text.body,
                    until: at + SEND_WITHIN_MS,
                };
                sender
                    .ask(db, dsp, &ask)
                    .err()
                    .map(|_| "refused".to_owned())
            }
        };
        asked += usize::from(text.left_out.is_none());
        db.add_automation_text(dsp, &text)?;
    }
    db.finish_automation_run(dsp, &run.id, SENT, None, at)?;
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
    for run in &reading {
        carry_on(db, state, dsp, run, at)?;
    }
    Ok(())
}

/// Does what's owed of the DSP's at `at`, writing only when something is.
pub(crate) async fn running(state: &Arc<State>, dsp: &str, at: i64) -> Result<()> {
    let of = dsp.to_owned();
    let owed = state.read(move |db| owed(db, &of, at)).await?;
    if owed.due.is_empty() && owed.reading.is_empty() {
        return Ok(());
    }
    let (of, shared) = (dsp.to_owned(), state.clone());
    state
        .run_serving(dsp, DOMAIN, move |db| tick(db, &shared, &of, at))
        .await
}

fn pass(state: Arc<State>, due: bool) -> Upkeep {
    Box::pin(async move {
        if !due {
            return;
        }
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

/// Sends `message` now, as the automation called `name` would write it, from the phone `from`
/// to `to` alone: with `words` in place of a scheduled person's. Refused while Dispatch Phone
/// is off for the DSP (`automations_phone_off`) or `from` isn't one of its connected phones
/// (`automations_no_phone`).
pub fn test(
    db: &Store,
    dsp: &str,
    name: &str,
    message: &str,
    words: &Words,
    (from, to): (&str, &str),
) -> Result<()> {
    let sender =
        texts::for_dsp(db, dsp)?.ok_or_else(|| Error::new("automations_phone_off", 409))?;
    let unready = sender.unready(db, dsp, from)?;
    ensure(
        unready != Some(Unready::NoPhone),
        "automations_no_phone",
        409,
    )?;
    let (key, at) = (crypto::id("test")?, now());
    let ask = Asked {
        key: &key,
        automation: "test",
        name,
        from,
        to,
        body: &written(message, words),
        until: at + TEST_WITHIN_MS,
    };
    sender.ask(db, dsp, &ask)
}

#[cfg(test)]
#[path = "../tests/backend/runs.rs"]
mod tests;
