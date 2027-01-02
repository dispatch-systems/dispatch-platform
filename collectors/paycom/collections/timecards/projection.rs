//! Published daily cards from an extracted Paycom record: reconcile reported hours,
//! then pair each day's punches without crossing pay-code rows.
use super::PERIOD_DAYS;
use dispatch_core::{Error, Result, db::s, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::mem::take;

/// Paycom can put the whole day's total on a different row from the hours it pays.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PayRow {
    pub pay_code: String,
    pub hours: Option<f64>,
    pub total_hours: Option<f64>,
}

impl PayRow {
    fn read(row: &Value) -> Self {
        // Some controls repeat their selected label. Collapse only an exact duplicate.
        let label = s(row, "payCode").trim();
        let pay_code = match label.split_once(" [") {
            Some((first, second)) if first.strip_prefix('[') == Some(second) => first,
            _ => label,
        };
        Self {
            pay_code: pay_code.into(),
            hours: row["hours"].as_f64(),
            total_hours: row["totalHours"].as_f64(),
        }
    }
}

pub(crate) fn project(record: &Value, employee: &str) -> Result<Vec<Value>> {
    let error = || Error::new("invalid_timecard_hours", 409);
    let days = record["days"].as_array().ok_or_else(error)?;
    let additional = record["additionalRows"].as_array().ok_or_else(error)?;
    ensure(
        days.len() == PERIOD_DAYS as usize && additional.len() <= 200,
        "invalid_timecard_hours",
        409,
    )?;
    let values = reconciled_hours(record, days, additional)?;
    let mut cards = Vec::new();
    for (index, day) in days.iter().enumerate() {
        let punches = paired_punches(day)?;
        let status = if day["missingPunch"] == true {
            "Missing punch"
        } else if punches.is_empty() {
            "No punches"
        } else {
            "Complete"
        };
        let mut card = json!({
            "employeeCode": employee,
            "date": day["date"],
            "hours": (values[index] * 100.).round() / 100.,
            "status": status,
            "punches": punches,
        });
        let rows = std::iter::once(day)
            .chain(additional.iter().filter(|row| row["date"] == day["date"]))
            .map(PayRow::read)
            .collect::<Vec<_>>();
        // Keep even uncoded rows on a mixed day. Dropping one could make it look like leave alone.
        if rows.iter().any(|row| !row.pay_code.is_empty()) {
            card["payRows"] = json!(rows);
        }
        cards.push(card);
    }
    Ok(cards)
}

fn hours(value: &Value) -> Option<f64> {
    value["totalHours"]
        .as_f64()
        .or_else(|| value["hours"].as_f64())
}

fn leading_hours(day: &Value) -> Option<f64> {
    if let Some(hours) = hours(day) {
        return Some(hours);
    }
    // DOM extraction folds all pay-code punches into the day.
    // Only row zero determines whether the leading row is empty;
    // additional rows contribute their own reported hours below.
    let no_missing_leading = day["missingPunch"] == false
        || day["unresolvedSlots"].as_array().is_some_and(|slots| {
            !slots.is_empty()
                && slots
                    .iter()
                    .all(|slot| slot.as_str().is_some_and(|slot| slot.contains(':')))
        });
    if no_missing_leading
        && day["punches"].as_array().is_some_and(|punches| {
            punches
                .iter()
                .all(|punch| punch["rowIndex"].as_u64().is_some_and(|row| row > 0))
        })
    {
        Some(0.)
    } else {
        None
    }
}

fn reconciled_hours(record: &Value, days: &[Value], additional: &[Value]) -> Result<Vec<f64>> {
    let base = days
        .iter()
        .map(|day| leading_hours(day).ok_or_else(|| Error::new("invalid_timecard_hours", 409)))
        .collect::<Result<Vec<_>>>()?;
    let rows = days
        .iter()
        .enumerate()
        .map(|(index, day)| {
            let additional_hours = additional
                .iter()
                .filter(|row| row["date"] == day["date"])
                .map(|row| hours(row).unwrap_or(0.))
                .sum::<f64>();
            base[index] + additional_hours
        })
        .collect::<Vec<_>>();
    let reported = days
        .iter()
        .enumerate()
        .map(|(index, day)| {
            let totals = std::iter::once(day)
                .chain(additional.iter().filter(|row| row["date"] == day["date"]))
                .filter_map(|row| row["totalHours"].as_f64())
                .collect::<Vec<_>>();
            if totals.is_empty() {
                rows[index]
            } else {
                totals.iter().sum()
            }
        })
        .collect::<Vec<_>>();
    [rows, base, reported]
        .into_iter()
        .find(|values| matches_totals(record, values))
        .ok_or_else(|| Error::new("provider_hours_mismatch", 409))
}

fn matches_totals(record: &Value, values: &[f64]) -> bool {
    if !values.iter().all(|value| value.is_finite() && *value >= 0.) {
        return false;
    }
    let Some(totals) = record["weeklyTotals"].as_array() else {
        return false;
    };
    if totals.len() != 2 {
        return false;
    }
    for (index, total) in totals.iter().enumerate() {
        let matches = total.as_f64().is_some_and(|total| {
            (values[index * 7..index * 7 + 7].iter().sum::<f64>() - total).abs() < 0.011
        });
        if !matches {
            return false;
        }
    }
    record["periodTotalHours"]
        .as_f64()
        .is_some_and(|total| (values.iter().sum::<f64>() - total).abs() < 0.011)
}

/// One pair of punches as a card holds it, each time with its kind: an in without its out
/// has none.
fn pair((r#in, in_kind): (Value, Value), (out, out_kind): (Value, Value)) -> Value {
    json!({
        "in": r#in,
        "out": out,
        "hours": null,
        "inKind": in_kind,
        "outKind": out_kind,
    })
}

fn paired_punches(day: &Value) -> Result<Vec<Value>> {
    let source = day["punches"]
        .as_array()
        .ok_or_else(|| Error::new("invalid_timecard_hours", 409))?;
    let none = || (Value::Null, Value::Null);
    let mut punches = Vec::new();
    // An in waiting for its out, with its kind.
    let mut pending = none();
    let mut row = Value::Null;
    for punch in source {
        if row != punch["rowIndex"] && !pending.0.is_null() {
            punches.push(pair(take(&mut pending), none()));
        }
        row = punch["rowIndex"].clone();
        let kind = if s(punch, "kind").is_empty() {
            Value::Null
        } else {
            punch["kind"].clone()
        };
        if s(punch, "slot").starts_with('i') {
            if !pending.0.is_null() {
                punches.push(pair(take(&mut pending), none()));
            }
            pending = (punch["displayTime"].clone(), kind);
        } else {
            punches.push(pair(
                take(&mut pending),
                (punch["displayTime"].clone(), kind),
            ));
        }
    }
    if !pending.0.is_null() {
        punches.push(pair(pending, none()));
    }
    Ok(punches)
}
