//! Whom an automation writes to: everyone Schedules has on a shift on a day, each once, by
//! their earliest shift, with the phone number the DSP knows them by.
use super::templates::{Words, day_name, first_name, time_of_day};
use dispatch_core::{Result, State, db::Store, manifest::people};
use dispatch_shifts_contract::{self as shifts, Kind};
use jiff::civil::Date;
use std::collections::BTreeSet;

/// Everyone scheduled on a day, as Schedules last read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audience {
    /// When Schedules finished the read holding the day, in milliseconds.
    pub read_at: i64,
    /// Each person once, the earliest start first.
    pub people: Vec<Recipient>,
}

/// Someone scheduled, as an automation writes to them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipient {
    /// Their name as the DSP's people have it, else as the schedule gives it.
    pub name: String,
    /// Who they are among the DSP's people, by their code, and their photo, once matched.
    pub code: Option<String>,
    pub photo: Option<String>,
    /// The number they're texted at: none for someone unmatched, or with no number.
    pub number: Option<String>,
    /// When their shift starts, in minutes after midnight.
    pub start_minute: i64,
    pub words: Words,
}

/// Everyone on a published shift on `day`, backups too with `backups`: none while Schedules is
/// off for the DSP or has read no schedule holding the day.
pub fn scheduled(
    db: &Store,
    state: &State,
    dsp: &str,
    day: Date,
    backups: bool,
) -> Result<Option<Audience>> {
    let Some(reader) = shifts::for_dsp(db, dsp)? else {
        return Ok(None);
    };
    let Some(read) = reader.day(db, dsp, &day.to_string())? else {
        return Ok(None);
    };
    let everyone = people::everyone(db, state, dsp)?;
    let mut seen = BTreeSet::new();
    let people = read
        .shifts
        .into_iter()
        .filter(|shift| {
            shift.published
                && (shift.kind == Kind::Working || (backups && shift.kind == Kind::Backup))
        })
        // The earliest of a driver's shifts, as they come in that order.
        .filter(|shift| seen.insert(shift.driver_id.clone()))
        .map(|shift| {
            let person = everyone.holding(reader.source(), &shift.driver_id);
            let name = person
                .map(|person| person.name.clone())
                .or(shift.driver_name)
                .unwrap_or_else(|| "Unknown driver".to_owned());
            Recipient {
                code: person.map(|person| person.code.clone()),
                photo: person.and_then(|person| person.photo.clone()),
                number: person.and_then(|person| person.phones.first().cloned()),
                start_minute: shift.start_minute,
                words: Words {
                    first_name: first_name(&name),
                    day: day_name(day),
                    shift_start: time_of_day(shift.start_minute),
                    shift_name: shift.shift_name,
                },
                name,
            }
        })
        .collect();
    Ok(Some(Audience {
        read_at: read.read_at,
        people,
    }))
}
