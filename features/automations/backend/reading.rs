//! What Automations's pages read: the DSP's automations with each one's latest run, the
//! templates, whom a message would go to tomorrow, and how each run's texts went.
use super::{
    audience,
    runs::{day_after, sends_at, zone},
    storage::{self, AutomationsStore, READING, SENT},
    templates::{TEMPLATES, Template, Words, written},
};
use crate::api::types::{
    Automation, AutomationsOverview, History, LastRun, Phone, Preview, PreviewPerson, Run,
    RunStatus, SentText, TextOutcome, Word,
};
use dispatch_communications_contract::{self as texts, Outcome};
use dispatch_core::{
    Result, State,
    accounts::Context,
    db::{Store, now},
    foundation::clock,
};
use jiff::civil::Date;
use std::collections::HashMap;

/// The most runs an automation's history lists.
const MOST_RUNS: usize = 30;

/// What a message's words read as before anyone is scheduled.
pub fn sample() -> Words {
    Words {
        first_name: "Aisha".into(),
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
        send_at: template.send_at.into(),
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

/// The automation `kept` as its card shows it, with its latest run, `last`.
pub fn shown(
    db: &Store,
    dsp: &str,
    kept: storage::Automation,
    last: Option<&storage::Run>,
) -> Result<Automation> {
    let zone = zone(db, dsp)?;
    let at = now();
    let today = clock::day(&zone, at);
    let next_at = if kept.enabled {
        let time = sends_at(&zone, today, &kept.send_at)?;
        Some(if time > at {
            time
        } else {
            sends_at(&zone, day_after(today)?, &kept.send_at)?
        })
    } else {
        None
    };
    let last = match last {
        None => None,
        Some(run) => {
            let texts = db.automation_texts(dsp, &run.id)?;
            Some(LastRun {
                day: run.day.clone(),
                status: status(&run.status),
                reason: run.reason.clone(),
                asked: texts.iter().filter(|text| text.left_out.is_none()).count(),
                total: texts.len(),
            })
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
    Ok(AutomationsOverview {
        automations,
        templates: TEMPLATES.iter().map(|each| template(each)).collect(),
        phones: phones(db, c)?,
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

/// Tomorrow where the DSP is.
pub fn tomorrow(db: &Store, dsp: &str) -> Result<Date> {
    day_after(clock::day(&zone(db, dsp)?, now()))
}

/// Whom `message` would go to tomorrow, and how it would read to each.
pub fn preview(
    db: &Store,
    state: &State,
    dsp: &str,
    message: &str,
    backups: bool,
) -> Result<Preview> {
    let day = tomorrow(db, dsp)?;
    let audience = audience::scheduled(db, state, dsp, day, backups)?;
    Ok(Preview {
        day: day.to_string(),
        read: audience.is_some(),
        people: audience
            .map(|audience| audience.people)
            .unwrap_or_default()
            .into_iter()
            .map(|person| PreviewPerson {
                text: written(message, &person.words),
                start: person.words.shift_start,
                has_number: person.number.is_some(),
                name: person.name,
                code: person.code,
                photo: person.photo,
            })
            .collect(),
        example: written(message, &sample()),
    })
}

/// The automation's latest runs, with how each one's texts went, as Dispatch Phone says now.
pub fn history(db: &Store, dsp: &str, automation: &str) -> Result<History> {
    db.automation(dsp, automation)?;
    let sender = texts::for_dsp(db, dsp)?;
    let mut runs = Vec::new();
    for run in db.automation_runs(dsp, automation, MOST_RUNS)? {
        let kept = db.automation_texts(dsp, &run.id)?;
        let keys: Vec<String> = kept
            .iter()
            .filter(|text| text.left_out.is_none())
            .map(|text| text.key.clone())
            .collect();
        let mut went: HashMap<String, Outcome> = match sender {
            Some(sender) => sender
                .outcomes(db, dsp, automation, &keys)?
                .into_iter()
                .collect(),
            None => HashMap::new(),
        };
        let texts = kept
            .into_iter()
            .map(|text| {
                let (outcome, reason) = match (text.left_out.as_deref(), went.remove(&text.key)) {
                    (Some("no_number"), _) => (TextOutcome::NoNumber, None),
                    (Some(_), _) => (TextOutcome::Refused, None),
                    (None, None) => (TextOutcome::Unknown, None),
                    (None, Some(Outcome::Waiting)) => (TextOutcome::Waiting, None),
                    (None, Some(Outcome::Sending)) => (TextOutcome::Sending, None),
                    (None, Some(Outcome::Sent)) => (TextOutcome::Sent, None),
                    (None, Some(Outcome::Delivered)) => (TextOutcome::Delivered, None),
                    (None, Some(Outcome::Failed(why))) => (TextOutcome::Failed, Some(why)),
                };
                SentText {
                    name: text.name,
                    body: text.body,
                    outcome,
                    reason,
                }
            })
            .collect();
        runs.push(Run {
            id: run.id,
            day: run.day,
            status: status(&run.status),
            reason: run.reason,
            texts,
        });
    }
    Ok(History { runs })
}
