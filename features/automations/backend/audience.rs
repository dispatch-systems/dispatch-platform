//! One message per person, from one complete schedule read. The preview and run use the
//! same calendar and formatting, even when a send waits across midnight.
use super::templates::{Words, day_name, first_name, time_of_day, written};
use crate::api::types::{Contact, Covers, Options};
use dispatch_communications_contract::{self as texts, AutomatedTexts, ChatWorkspace};
use dispatch_core::{Result, State, db::Store, foundation::crypto, manifest::people};
use dispatch_shifts_contract::{self as shifts, Day, Kind, ScheduledShifts, Shift};
use jiff::{ToSpan, civil::Date};
use std::collections::{BTreeMap, HashMap};

pub struct Audience {
    pub incomplete: bool,
    pub people: Vec<Recipient>,
}

pub struct Recipient {
    pub name: String,
    pub code: Option<String>,
    pub photo: Option<String>,
    pub sms: SmsChoices,
    pub accounts: Vec<Contact>,
    pub shifts: usize,
    pub words: Words,
    backup: bool,
}

impl Recipient {
    pub fn revision(&self, db: &Store, dsp: &str, period: Period, body: &str) -> Result<String> {
        let numbers: Vec<_> = self
            .sms
            .available
            .iter()
            .map(|(contact, _)| contact)
            .collect();
        let snapshot = serde_json::to_string(&(
            "automations:employee-test",
            dsp,
            period.first.to_string(),
            period.last.to_string(),
            &self.code,
            &self.name,
            body,
            numbers,
            &self.accounts,
        ))?;
        Ok(crypto::hex(&crypto::hmac(&db.key, &snapshot)))
    }

    pub fn body(&self, message: &str) -> String {
        let body = written(message, &self.words);
        if self.backup {
            if message == super::templates::SHIFT_REMINDER.message {
                format!(
                    "Hi {}, you're a backup tomorrow, {} at {}.",
                    self.words.first_name, self.words.day, self.words.shift_start
                )
            } else {
                format!("Backup: {body}")
            }
        } else {
            body
        }
    }
}

#[derive(Clone, Copy)]
pub struct Period {
    pub first: Date,
    pub last: Date,
    /// Whether its message lists each shift of its days: a week sent on its Saturday is one day.
    weekly: bool,
}
impl Period {
    /// The days a message sent on `day` is about.
    pub fn of(day: Date, covers: Covers) -> Self {
        // How many days are left of the Sunday–Saturday week after `day`.
        let left = 6 - i64::from(day.weekday().to_sunday_zero_offset());
        let (first, last) = match covers {
            Covers::Tomorrow => (1, 1),
            Covers::NextWeek => (left + 1, left + 7),
            Covers::ThisWeek => (0, left),
        };
        Self {
            first: day + first.days(),
            last: day + last.days(),
            weekly: covers.weekly(),
        }
    }
    /// Its days as a message names them: "Dec 20 - Dec 26", or the one day of a week's last.
    fn dates(self) -> String {
        let first = self.first.strftime("%b %-d").to_string();
        if self.first == self.last {
            return first;
        }
        format!("{first} - {}", self.last.strftime("%b %-d"))
    }
    fn days(self) -> impl Iterator<Item = Date> {
        self.first
            .series(1.day())
            .take_while(move |day| *day <= self.last)
    }
}

fn lines(period: Period, shifts: &[(Date, Shift)], backups: bool, options: &Options) -> String {
    let mut rows = Vec::new();
    for date in period.days() {
        let label = date.strftime("%a %-d");
        let mut found = false;
        for (_, shift) in shifts.iter().filter(|(day, _)| *day == date) {
            found = true;
            // An omitted backup still occupies this day.
            if !backups && shift.kind == Kind::Backup {
                continue;
            }
            let mut row = format!("{label} - {}", time_of_day(shift.start_minute));
            if options.names && !shift.shift_name.is_empty() {
                row.push_str(" - ");
                row.push_str(&shift.shift_name);
            }
            if shift.kind == Kind::Backup {
                row.push_str(" (Backup)");
            }
            rows.push(row);
        }
        if !found && options.days_off {
            rows.push(format!("{label} - Off"));
        }
    }
    rows.join("\n")
}

/// Each day of a period, as Schedules read them at once.
struct Days {
    read_at: i64,
    days: Vec<(Date, Day)>,
}
/// The days of `period`: none until Schedules has read them all at once.
fn read(
    db: &Store,
    dsp: &str,
    reader: &dyn ScheduledShifts,
    period: Period,
) -> Result<Option<Days>> {
    let mut days: Vec<(Date, Day)> = Vec::new();
    for date in period.days() {
        let Some(day) = reader.day(db, dsp, &date.to_string())? else {
            return Ok(None);
        };
        if days
            .last()
            .is_some_and(|(_, last)| last.read_at != day.read_at)
        {
            return Ok(None);
        }
        days.push((date, day));
    }
    let read_at = days.last().map(|(_, day)| day.read_at);
    Ok(read_at.map(|read_at| Days { read_at, days }))
}
/// When Schedules read `period`, as `scheduled` takes it: cheap beside making the audience.
pub fn read_at(db: &Store, dsp: &str, period: Period) -> Result<Option<i64>> {
    let Some(reader) = shifts::for_dsp(db, dsp)? else {
        return Ok(None);
    };
    Ok(read(db, dsp, reader, period)?.map(|read| read.read_at))
}

/// Whom a message about `period` goes to, by a schedule read at `since` or later: none until
/// Schedules has one.
pub fn scheduled(
    db: &Store,
    state: &State,
    dsp: &str,
    period: Period,
    since: i64,
    backups: bool,
    options: &Options,
) -> Result<Option<Audience>> {
    let Some(reader) = shifts::for_dsp(db, dsp)? else {
        return Ok(None);
    };
    let weekly = period.weekly;
    let Some(read) = read(db, dsp, reader, period)?.filter(|read| read.read_at >= since) else {
        return Ok(None);
    };
    let everyone = people::everyone(db, state, dsp)?;
    let mut groups: Vec<Vec<(Date, Shift)>> = Vec::new();
    let mut index = HashMap::new();
    let mut incomplete = false;
    for (date, day) in read.days {
        for shift in day.shifts {
            if shift.kind == Kind::Off {
                continue;
            }
            if !shift.published {
                incomplete |= weekly;
                continue;
            }
            let code = everyone
                .holding(reader.source(), &shift.driver_id)
                .map(|p| &p.code);
            let key = (code.is_some(), code.unwrap_or(&shift.driver_id).clone());
            let at = *index.entry(key).or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
            groups[at].push((date, shift));
        }
    }
    let sender = texts::for_dsp(db, dsp)?;
    let workspaces = match sender {
        Some(sender) => sender.workspaces(db, dsp)?,
        None => Vec::new(),
    };
    let people = groups
        .into_iter()
        .filter_map(|group| {
            let working = group.iter().filter(|(_, s)| s.kind == Kind::Working);
            let (date, shift) = match working.clone().next() {
                Some(primary) => primary,
                None if backups => group.first()?,
                None => return None,
            };
            let person = everyone.holding(reader.source(), &shift.driver_id);
            let name = person
                .map(|p| p.name.clone())
                .or_else(|| shift.driver_name.clone())
                .unwrap_or_else(|| "Unknown driver".into());
            let sms = match (person, sender) {
                (None, _) => SmsChoices::missing("no_profile"),
                (_, None) => SmsChoices::missing("communications_off"),
                (Some(p), Some(sender)) => numbers(db, dsp, &everyone, p, sender),
            };
            let accounts = person.map(|p| accounts(p, &workspaces)).unwrap_or_default();
            let words = Words {
                first_name: first_name(&name),
                day: day_name(*date),
                shift_start: time_of_day(shift.start_minute),
                shift_name: shift.shift_name.clone(),
                week_dates: period.dates(),
                weekly_schedule: if weekly {
                    lines(period, &group, backups, options)
                } else {
                    String::new()
                },
            };
            Some(Recipient {
                name,
                code: person.map(|p| p.code.clone()),
                photo: person.and_then(|p| p.photo.clone()),
                sms,
                accounts,
                shifts: if backups {
                    group.len()
                } else {
                    working.count()
                },
                words,
                backup: !weekly && shift.kind == Kind::Backup,
            })
        })
        .collect::<Vec<_>>();
    Ok(Some(Audience {
        incomplete: incomplete || weekly && people.is_empty(),
        people,
    }))
}

#[derive(Default)]
pub struct SmsChoices {
    pub available: Vec<(Contact, String)>,
    pub blocked: BTreeMap<String, &'static str>,
    pub issue: Option<&'static str>,
}

impl SmsChoices {
    fn missing(reason: &'static str) -> Self {
        Self {
            issue: Some(reason),
            ..Self::default()
        }
    }

    pub fn selected(&self, id: &str) -> std::result::Result<&(Contact, String), &'static str> {
        if id.is_empty() {
            return self
                .available
                .first()
                .ok_or(self.issue.unwrap_or("no_number"));
        }
        self.available
            .iter()
            .find(|(contact, _)| contact.id == id)
            .ok_or_else(|| self.blocked.get(id).copied().unwrap_or("number_changed"))
    }
}

// A directory can list the same phone from several sources. Keep the preferred
// spelling, and keep a pinned US number stable across changes in country-code formatting.
fn numbers(
    db: &Store,
    dsp: &str,
    everyone: &people::Everyone,
    person: &people::Person,
    sender: &dyn AutomatedTexts,
) -> SmsChoices {
    let mut issue = if person.phones.is_empty() {
        "no_number"
    } else {
        "invalid_number"
    };
    let mut found: Vec<(Contact, String)> = Vec::new();
    let mut blocked = BTreeMap::new();
    let mut endings = HashMap::<String, Vec<_>>::new();
    for (index, number) in person.phones.iter().enumerate() {
        let Some(destination) = sender.sms_destination(number) else {
            continue;
        };
        // Compare and sign the queue's exact address. A leading + can change
        // the country even when every digit stays the same.
        let id = crypto::sign(
            &db.key,
            &format!("automations:phone:{dsp}:{}:{destination}", person.code),
        );
        let owners = everyone.by_phone(number);
        if owners.len() != 1 {
            if owners.len() > 1 {
                let former = owners.len() == 2
                    && !person.role.left()
                    && owners
                        .iter()
                        .any(|other| other.role == people::PersonRole::Offboarded);
                let reason = if former {
                    "offboarded_number"
                } else {
                    "shared_number"
                };
                blocked.insert(id, reason);
                if issue != "shared_number" {
                    issue = reason;
                }
            }
            continue;
        }
        if found.iter().any(|(contact, _)| contact.id == id) {
            continue;
        }
        let digits = destination.trim_start_matches('+');
        let label = format!("••• {}", &digits[digits.len().saturating_sub(4)..]);
        let region = if destination.starts_with("+1") {
            "+1"
        } else if destination.starts_with('+') {
            "International"
        } else {
            "Short code"
        };
        endings
            .entry(label.clone())
            .or_default()
            .push((found.len(), region, index + 1));
        found.push((
            Contact {
                id,
                label,
                team: String::new(),
            },
            number.clone(),
        ));
    }
    // Keep the last four private digits as the only ones shown. Directory order
    // distinguishes two numbers even when their region and ending both match.
    for (label, matches) in endings {
        if matches.len() > 1 {
            for (at, region, position) in matches {
                found[at].0.label = format!("{region} {label} · Phone {position}");
            }
        }
    }
    let issue = found.is_empty().then_some(issue);
    SmsChoices {
        available: found,
        blocked,
        issue,
    }
}

fn accounts(person: &people::Person, teams: &[ChatWorkspace]) -> Vec<Contact> {
    let mut found = Vec::new();
    for id in person
        .ids
        .iter()
        .filter(|(source, _)| source.as_str() == "slack")
        .flat_map(|(_, ids)| ids)
    {
        let Some((team, user)) = id.split_once(':') else {
            continue;
        };
        if let Some(member) = teams
            .iter()
            .find(|t| t.id == team)
            .and_then(|t| t.members.iter().find(|m| m.id == user))
        {
            found.push(Contact {
                id: user.into(),
                team: team.into(),
                label: member.name.clone(),
            });
        }
    }
    found
}
