//! Daily cards from the punches Paycom's API lists for one employee. The API offers the
//! punches alone, not the hours Paycom's own timecard totals, so a day's hours here are the
//! time between each in and its out, and the hours entered without a punch, counted as the
//! timecard counts them. It alone adds the hour California has an employer pay for a meal
//! missed or taken late, which nobody worked.
use super::{EmployeeTimecardPeriod, roster::shown};
use crate::codes;
use dispatch_core::{
    Error, Result,
    db::s,
    ensure,
    foundation::{clock, observability},
};
use jiff::{
    Timestamp, ToSpan,
    civil::{Date, DateTime},
    tz::TimeZone,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn unreadable() -> Error {
    Error::new(codes::API_UNREADABLE.as_str(), 502)
}

/// What a punch does, from Paycom's type for it.
#[derive(Clone, Copy)]
enum Kind {
    /// It clocks in, named as the timecard shows it.
    In(&'static str),
    /// It clocks out.
    Out(&'static str),
    /// A type not known here, which may do either.
    Unknown,
}
impl Kind {
    /// What a punch of the type `value`, Paycom's two letters or its name, does: nothing for
    /// a transfer, which moves a running clock to another job. A break reads as a lunch, as
    /// it does on the timecard's pages.
    fn of(value: &str) -> Option<Self> {
        Some(match value.to_ascii_uppercase().as_str() {
            "ID" | "IN DAY" => Self::In("IN DAY"),
            "OD" | "OUT DAY" => Self::Out("OUT DAY"),
            "OL" | "OUT LUNCH" | "OB" | "OUT BREAK" => Self::Out("OUT LUNCH"),
            "IL" | "IN LUNCH" | "IB" | "IN BREAK" => Self::In("IN LUNCH"),
            // Its import guide's types for one; IX is what TR replaced.
            "TR" | "IX" | "TRANSFER" | "IN TRANSFER" | "OUT TRANSFER" => return None,
            _ => Self::Unknown,
        })
    }
    fn name(self) -> Option<&'static str> {
        match self {
            Self::In(name) | Self::Out(name) => Some(name),
            Self::Unknown => None,
        }
    }
}

/// One punch, as the timecard shows it.
struct Stamp {
    at: Timestamp,
    kind: Kind,
}

/// When a punch was made. Paycom writes what the clock showed where the DSP is, and after it the
/// offset of its own office from UTC, wherever that DSP is, so the offset is passed over.
fn time(value: &Value, zone: &TimeZone) -> Result<Timestamp> {
    value
        .as_str()
        .and_then(|text| text.trim().parse::<DateTime>().ok())
        .and_then(|local| clock::instant(zone, local))
        .and_then(|at| Timestamp::from_millisecond(at).ok())
        .ok_or_else(unreadable)
}

/// The hundredths of an hour from an in to its out, by the minute each clock showed and rounded
/// for each pair, as Paycom's timecard counts them.
fn hundredths(entered: Timestamp, left: Timestamp) -> i64 {
    let minute = |at: Timestamp| at.as_second().div_euclid(60);
    ((minute(left) - minute(entered)) * 5 + 1) / 3
}

/// A count Paycom sends as a number or as its text.
pub(super) fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
        .filter(|number: &f64| number.is_finite())
}

/// The entries of a punch history that are a punch, and those that are hours without one.
const PUNCH: i64 = 1;
pub(crate) const HOURS: i64 = 2;
/// What a row of a punch history is an entry of, by Paycom's number for it.
pub(crate) fn entry(row: &Value) -> Result<i64> {
    Ok(number(&row["entrytype"]).ok_or_else(unreadable)? as i64)
}

fn deleted(row: &Value) -> bool {
    number(&row["isdeleted"]).is_some_and(|flag| flag != 0.) || row["isdeleted"] == true
}

/// The punches a punch audit lists as they stand now, beside those changed and deleted.
pub(crate) fn audited(answer: &[Value]) -> Result<&[Value]> {
    match answer.first() {
        None => Ok(&[]),
        Some(record) => record["active"]
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(unreadable),
    }
}

/// Whether Paycom rounds the audited `punches`: it totals more than one in ten by another time
/// (`effective`) than the one it was made at, and more than one in all, which are no stray's.
/// Unreadable when none was made at a time, or as many don't say what they're totalled by.
/// Hours entered without a punch have no time there.
pub(super) fn rounded(punches: &[&Value]) -> Result<bool> {
    let made = punches
        .iter()
        .map(|punch| (s(punch, "punchtime"), s(punch, "effective")))
        .filter(|(at, _)| !at.is_empty())
        .collect::<Vec<_>>();
    let many = |some: usize| some * 10 > made.len();
    let unsaid = made.iter().filter(|(_, counted)| counted.is_empty());
    let read = (punches.is_empty() || !made.is_empty()) && !many(unsaid.count());
    ensure(read, codes::API_UNREADABLE.as_str(), 502)?;
    let moved = made
        .iter()
        .filter(|(at, counted)| !counted.is_empty() && at != counted)
        .count();
    Ok(moved > 1 && many(moved))
}

fn pair(entered: Option<&Stamp>, left: Option<&Stamp>, zone: &TimeZone) -> Value {
    let shown = |stamp: &Stamp| zone.to_datetime(stamp.at).strftime("%I:%M %p").to_string();
    json!({
        "in": entered.map(shown),
        "out": left.map(shown),
        "hours": null,
        "inKind": entered.and_then(|stamp| stamp.kind.name()),
        "outKind": left.and_then(|stamp| stamp.kind.name()),
    })
}

/// The fourteen cards of `period` for the employee `code`, from the rows of their punch
/// history, read where the DSP is. A punch of a type not known here is kept without a kind,
/// in or out, so its day reads as missing a punch and asks to be reviewed.
pub(crate) fn cards(
    rows: &[Value],
    code: &str,
    period: &EmployeeTimecardPeriod,
    zone: &TimeZone,
) -> Result<Vec<Value>> {
    let start = period.start()?;
    let mut stamps = Vec::new();
    // Hours entered without a punch, as paid leave is, by the day they are entered on.
    let mut entered: BTreeMap<Date, i64> = BTreeMap::new();
    let mut unknown = None;
    for row in rows.iter().filter(|row| !deleted(row)) {
        let at = time(&row["punchtime"], zone)?;
        match entry(row)? {
            PUNCH => {
                let punched = s(row, "punchtype").trim();
                ensure(!punched.is_empty(), codes::API_UNREADABLE.as_str(), 502)?;
                let Some(kind) = Kind::of(punched) else {
                    continue;
                };
                if matches!(kind, Kind::Unknown) {
                    unknown = Some(&row["punchtype"]);
                }
                stamps.push(Stamp { at, kind });
            }
            HOURS => {
                let hours = number(&row["hours"]).ok_or_else(unreadable)?;
                *entered.entry(zone.to_datetime(at).date()).or_default() +=
                    (hours * 100.).round() as i64;
            }
            // Earnings and units add no time to a day.
            3 | 4 => {}
            _ => return Err(unreadable()),
        }
    }
    if let Some(punched) = unknown {
        observability::event(
            "warn",
            "paycom.punch_type",
            json!({"unknown":shown(punched)}),
        );
    }
    stamps.sort_by_key(|stamp| stamp.at);
    // A punch belongs to the day its shift began: an IN DAY's own, and what follows it until
    // its OUT DAY, so a shift that ends after midnight stays on one card. A shift never closed
    // doesn't take the next day's punches with it.
    let mut days: BTreeMap<Date, Vec<&Stamp>> = BTreeMap::new();
    let mut shift: Option<Date> = None;
    for stamp in &stamps {
        let date = zone.to_datetime(stamp.at).date();
        let day = match shift {
            Some(began)
                if stamp.kind.name() != Some("IN DAY") && (date - began).get_days() <= 1 =>
            {
                began
            }
            _ => date,
        };
        match stamp.kind {
            Kind::Unknown => {}
            Kind::Out("OUT DAY") => shift = None,
            _ => shift = Some(day),
        }
        days.entry(day).or_default().push(stamp);
    }
    (0..super::PERIOD_DAYS)
        .map(|offset| {
            let date = start + offset.days();
            let mut punches = Vec::new();
            let mut worked = 0;
            let mut open: Option<&Stamp> = None;
            for &stamp in days.get(&date).map_or(&[][..], Vec::as_slice) {
                match stamp.kind {
                    Kind::In(_) => {
                        if let Some(unclosed) = open.replace(stamp) {
                            punches.push((unclosed.at, pair(Some(unclosed), None, zone)));
                        }
                    }
                    Kind::Out(_) => {
                        let entered = open.take();
                        if let Some(entered) = entered {
                            worked += hundredths(entered.at, stamp.at);
                        }
                        let began = entered.unwrap_or(stamp).at;
                        punches.push((began, pair(entered, Some(stamp), zone)));
                    }
                    Kind::Unknown => punches.push((stamp.at, pair(Some(stamp), None, zone))),
                }
            }
            if let Some(unclosed) = open {
                punches.push((unclosed.at, pair(Some(unclosed), None, zone)));
            }
            punches.sort_by_key(|(began, _)| *began);
            let punches = punches
                .into_iter()
                .map(|(_, punch)| punch)
                .collect::<Vec<_>>();
            let missing = punches
                .iter()
                .any(|punch| punch["in"].is_null() || punch["out"].is_null());
            let hours = (worked + entered.get(&date).copied().unwrap_or(0)) as f64 / 100.;
            ensure(
                (0.0..=48.0).contains(&hours),
                codes::INVALID_TIMECARD_HOURS.as_str(),
                409,
            )?;
            Ok(json!({
                "employeeCode": code,
                "date": date.to_string(),
                "hours": hours,
                "status": if missing {
                    "Missing punch"
                } else if punches.is_empty() {
                    "No punches"
                } else {
                    "Complete"
                },
                "punches": punches,
            }))
        })
        .collect()
}

#[cfg(test)]
#[path = "../../tests/backend/collections/timecards/punches.rs"]
mod tests;
