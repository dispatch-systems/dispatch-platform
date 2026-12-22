//! What Automations's pages read: the DSP's automations with each one's latest run, the
//! templates, whom a message would go to, and how each run's texts went.
use super::{
    audience,
    runs::{sends_at, weekly_claimed, zone},
    storage::{self, AutomationsStore, READING, SENT},
    templates::{self, TEMPLATES, Template, Words, written},
};
use crate::api::types::{
    Automation, AutomationsOverview, History, LastRun, Phone, Preview, PreviewPerson, Run,
    RunDetails, RunStatus, SentText, TextOutcome, Word,
};
use dispatch_communications_contract::{self as texts, Outcome};
use dispatch_core::{
    Result, State,
    accounts::Context,
    db::{Store, now},
    foundation::clock,
};

use jiff::{ToSpan, civil::Date};
use std::collections::HashMap;

/// The most runs an automation's history lists.
const MOST_RUNS: usize = 30;

/// What a message's words read as before anyone is scheduled.
pub fn sample() -> Words {
    Words {
        first_name: "Aisha".into(),
        week_dates: "Dec 20-26".into(),
        weekly_schedule: "Sun 20 - 10:30 AM\nMon 21 - 10:30 AM\nWed 23 - 10:30 AM".into(),
        day: "Thursday".into(),
        shift_start: "10:20 AM".into(),
        shift_name: "Morning".into(),
    }
}
fn status(status: &str) -> RunStatus {
    match status {
        READING => RunStatus::Reading,
        SENT => RunStatus::Sent,
        _ => RunStatus::Skipped,
    }
}
fn template(template: &Template) -> crate::api::types::Template {
    crate::api::types::Template {
        id: template.id.into(),
        name: template.name.into(),
        group: template.group.into(),
        covers: template.covers,
        send_at: template.send_at.into(),
        weekday: template.weekday,
        message: template.message.into(),
        words: template
            .words
            .iter()
            .map(|(id, label)| Word {
                id: (*id).into(),
                label: (*label).into(),
            })
            .collect(),
        sample: written(template.message, &sample()),
    }
}

/// The saved card and a draft preview use the same next send, including a slot
/// already claimed by Run now. An empty time previews a run today.
pub struct Timing<'a> {
    pub id: &'a str,
    pub template: &'a str,
    pub send_at: &'a str,
    pub weekday: u8,
}
impl Timing<'_> {
    pub(super) fn next(&self, db: &Store, dsp: &str, at: i64) -> Result<(Date, i64)> {
        let zone = zone(db, dsp)?;
        let today = clock::day(&zone, at);
        if self.send_at.is_empty() {
            return Ok((today, at));
        }
        let weekly = templates::weekly(self.template);
        let offset = if weekly {
            (i64::from(self.weekday) - i64::from(today.weekday().to_sunday_zero_offset()))
                .rem_euclid(7)
        } else {
            0
        };
        let due = today + offset.days();
        let time = sends_at(&zone, due, self.send_at)?;
        let claimed = !self.id.is_empty()
            && (db
                .automation_run_on(dsp, self.id, &due.to_string())?
                .is_some()
                || (weekly && weekly_claimed(db, dsp, self.id, due)?));
        if time > at && !claimed {
            return Ok((due, time));
        }
        let next = if weekly {
            due + 7.days()
        } else {
            super::runs::day_after(due)?
        };
        Ok((next, sends_at(&zone, next, self.send_at)?))
    }
}

/// The automation `kept` as its card shows it, with its latest run, `last`.
pub fn shown(
    db: &Store,
    dsp: &str,
    kept: storage::Automation,
    last: Option<&storage::Run>,
) -> Result<Automation> {
    // One of a template this version doesn't know never runs, so it has no next send.
    let next_at = if kept.enabled && templates::covers(&kept.template).is_ok() {
        let timing = Timing {
            id: &kept.id,
            template: &kept.template,
            send_at: &kept.send_at,
            weekday: kept.options.weekday,
        };
        Some(timing.next(db, dsp, now())?.1)
    } else {
        None
    };
    let last = match last {
        None => None,
        Some(run) => {
            let asks = db.automation_asks(dsp, &run.id)?;
            Some(went(run, &asks, &results(db, dsp, &kept.id, &asks)?))
        }
    };
    Ok(Automation {
        id: kept.id,
        template: kept.template,
        name: kept.name,
        enabled: kept.enabled,
        send_at: kept.send_at,
        backups: kept.backups,
        phone: kept.phone,
        options: kept.options,
        message: kept.message,
        next_at,
        last,
    })
}

pub fn overview(db: &Store, c: &Context) -> Result<AutomationsOverview> {
    let dsp = c.dsp.id.as_str();
    let latest: HashMap<String, storage::Run> = db
        .latest_automation_runs(dsp)?
        .into_iter()
        .map(|run| (run.automation_id.clone(), run))
        .collect();
    let automations = db
        .automations(dsp)?
        .into_iter()
        .map(|kept| {
            let last = latest.get(&kept.id);
            shown(db, dsp, kept, last)
        })
        .collect::<Result<_>>()?;
    let may_chat = texts::for_dsp(db, dsp)?.is_some_and(|sender| sender.may_chat(c));
    Ok(AutomationsOverview {
        automations,
        templates: TEMPLATES.iter().map(|each| template(each)).collect(),
        phones: phones(db, c)?,
        may_chat,
        workspaces: super::delivery::workspaces(db, dsp)?
            .into_iter()
            .map(|t| crate::api::types::Workspace {
                id: t.id,
                name: t.name,
                members: if may_chat && c.can("automations.manage") {
                    t.members
                        .into_iter()
                        .map(|m| crate::api::types::Contact {
                            id: m.id,
                            label: m.name,
                            team: String::new(),
                        })
                        .collect()
                } else {
                    vec![]
                },
            })
            .collect(),
    })
}

/// The DSP's connected phones, as the member `c` reads them: none while Dispatch Phone is off
/// for it.
pub fn phones(db: &Store, c: &Context) -> Result<Vec<Phone>> {
    let dsp = c.dsp.id.as_str();
    let Some(sender) = texts::for_dsp(db, dsp)? else {
        return Ok(Vec::new());
    };
    let shown = |phone: texts::Phone| {
        Ok(Phone {
            may_text: sender.may_text(db, c, &phone.id)?,
            id: phone.id,
            name: phone.name,
            number: phone.number,
            online: phone.online,
        })
    };
    sender.phones(db, dsp)?.into_iter().map(shown).collect()
}

pub fn preview(
    db: &Store,
    state: &State,
    dsp: &str,
    message: &str,
    backups: bool,
    timing: Timing,
    options: &crate::api::types::Options,
) -> Result<Preview> {
    let at = now();
    let (due, _) = timing.next(db, dsp, at)?;
    // A draft read with no template named is a daily reminder's.
    let covers = templates::covers(timing.template).unwrap_or(crate::api::types::Covers::Tomorrow);
    let weekly = covers.weekly();
    let period = audience::Period::of(due, covers);
    // Keep a future reminder available for inspection without offering it as
    // today's test. A weekly message names its actual date range.
    let can_test = !message.trim().is_empty() && (weekly || due == clock::day(&zone(db, dsp)?, at));
    let audience = audience::scheduled(db, state, dsp, period, 0, backups, options)?;
    Ok(Preview {
        can_test,
        day: period.first.to_string(),
        end: period.last.to_string(),
        incomplete: audience.as_ref().is_some_and(|a| a.incomplete),
        read: audience.is_some(),
        people: audience
            .map(|a| a.people)
            .unwrap_or_default()
            .into_iter()
            .map(|p| {
                let text = p.body(message);
                Ok(PreviewPerson {
                    revision: p.revision(db, dsp, period, &text)?,
                    text,
                    start: p.words.shift_start,
                    has_number: !p.sms.available.is_empty(),
                    number_issue: p.sms.issue.map(str::to_owned),
                    blocked_numbers: p.sms.blocked,
                    numbers: p.sms.available.into_iter().map(|(c, _)| c).collect(),
                    accounts: p.accounts,
                    shifts: p.shifts,
                    name: p.name,
                    code: p.code,
                    photo: p.photo,
                })
            })
            .collect::<Result<_>>()?,
        example: written(message, &sample()),
    })
}

fn results(
    db: &Store,
    dsp: &str,
    automation: &str,
    asks: &[storage::Ask],
) -> Result<HashMap<String, Outcome>> {
    let Some(sender) = texts::for_dsp(db, dsp)? else {
        return Ok(HashMap::new());
    };
    let (chat, sms): (Vec<_>, Vec<_>) = asks
        .iter()
        .filter(|ask| !ask.left_out)
        .partition(|ask| ask.channel == "slack");
    let keys = |rows: Vec<&storage::Ask>| {
        rows.into_iter()
            .map(|ask| ask.key.clone())
            .collect::<Vec<_>>()
    };
    let mut outcomes = HashMap::new();
    if !sms.is_empty() {
        outcomes.extend(sender.outcomes(db, dsp, automation, &keys(sms))?);
    }
    if !chat.is_empty() {
        outcomes.extend(sender.chat_outcomes(db, dsp, automation, &keys(chat))?);
    }
    Ok(outcomes)
}

/// Whether a text is still to go.
fn pending(outcome: &Outcome) -> bool {
    matches!(outcome, Outcome::Waiting | Outcome::Sending)
}
/// How `run` went, by its `asks` and the `outcomes` of its texts.
fn went(run: &storage::Run, asks: &[storage::Ask], outcomes: &HashMap<String, Outcome>) -> LastRun {
    let count = |of: fn(&Outcome) -> bool| outcomes.values().filter(|outcome| of(outcome)).count();
    LastRun {
        day: run.day.clone(),
        status: status(&run.status),
        reason: run.reason.clone(),
        asked: asks.iter().filter(|ask| !ask.left_out).count(),
        total: asks.len(),
        delivered: count(|outcome| matches!(outcome, Outcome::Delivered)),
        sent: count(|outcome| matches!(outcome, Outcome::Sent)),
        failed: count(|outcome| matches!(outcome, Outcome::Failed(_))),
        pending: count(pending),
    }
}

/// The automation's latest runs, with how many each reached, as Dispatch Phone says now.
pub fn history(db: &Store, dsp: &str, automation: &str) -> Result<History> {
    db.automation(dsp, automation)?;
    let mut runs = Vec::new();
    for run in db.automation_runs(dsp, automation, MOST_RUNS)? {
        let asks = db.automation_asks(dsp, &run.id)?;
        let outcomes = results(db, dsp, automation, &asks)?;
        runs.push(Run {
            went: went(&run, &asks, &outcomes),
            id: run.id,
            manual_by: run.manual_by,
        });
    }
    Ok(History { runs })
}

/// The run `id` of the automation, with how each of its texts went and, while some are still to
/// go, how long they have to wait.
pub fn run(db: &Store, dsp: &str, automation: &str, id: &str) -> Result<RunDetails> {
    let run = db.automation_run(dsp, automation, id)?;
    let kept = db.automation_texts(dsp, &run.id)?;
    let asks: Vec<_> = kept.iter().map(storage::Ask::from).collect();
    let mut outcomes = results(db, dsp, automation, &asks)?;
    let went = went(&run, &asks, &outcomes);
    let progress = match texts::for_dsp(db, dsp)? {
        Some(sender) if went.pending > 0 => {
            let going: Vec<&str> = outcomes
                .iter()
                .filter(|(_, outcome)| pending(outcome))
                .map(|(key, _)| key.as_str())
                .collect();
            sender.progress(db, dsp, automation, &going)?
        }
        _ => HashMap::new(),
    };
    let mut eta_seconds = None;
    let mut stalled = false;
    let texts = kept
        .into_iter()
        .map(|text| {
            let went = outcomes.remove(&text.key);
            let waits = went.as_ref().is_some_and(pending);
            let (outcome, mut reason) = match (text.left_out.as_deref(), went) {
                (Some("no_number"), _) => (TextOutcome::NoNumber, None),
                (Some(why), _) => (TextOutcome::Refused, Some(why.to_owned())),
                (None, None) => (TextOutcome::Unknown, None),
                (None, Some(Outcome::Waiting)) => (TextOutcome::Waiting, None),
                (None, Some(Outcome::Sending)) => (TextOutcome::Sending, None),
                (None, Some(Outcome::Sent)) => (TextOutcome::Sent, None),
                (None, Some(Outcome::Delivered)) => (TextOutcome::Delivered, None),
                (None, Some(Outcome::Failed(why))) => (TextOutcome::Failed, Some(why)),
            };
            if waits {
                if let Some(estimate) = progress.get(&text.key) {
                    eta_seconds = Some(eta_seconds.unwrap_or(0).max(estimate.seconds as usize));
                    if estimate.offline {
                        stalled = true;
                        reason = Some("waiting_for_phone".into());
                    } else if estimate.slowed {
                        reason = Some(
                            if text.channel == "slack" {
                                "slack_slowed"
                            } else {
                                "phone_slowed"
                            }
                            .into(),
                        );
                    }
                } else {
                    stalled = true;
                }
            }
            SentText {
                name: text.name,
                body: text.body,
                channel: text.channel,
                outcome,
                reason,
            }
        })
        .collect();
    Ok(RunDetails {
        run: Run {
            id: run.id,
            manual_by: run.manual_by,
            went,
        },
        eta_seconds: if stalled { None } else { eta_seconds },
        texts,
    })
}
