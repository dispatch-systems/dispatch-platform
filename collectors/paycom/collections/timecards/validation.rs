use dispatch_core::{Error, Result, db::s, ensure, foundation::validate as v};
use serde_json::Value;
use std::collections::HashSet;

/// The most characters a phone number is kept with, however Paycom writes it.
pub(super) const LONGEST_PHONE: usize = 64;

fn validate_pay_rows(value: &Value) -> Result<()> {
    let invalid = || Error::new("invalid_pay_rows", 400);
    let rows = value.as_array().ok_or_else(invalid)?;
    // The page allows one leading row and up to sixteen additional rows per date.
    ensure((1..=17).contains(&rows.len()), "invalid_pay_rows", 400)?;
    for (index, row) in rows.iter().enumerate() {
        v::fields(row, &["payCode", "hours", "totalHours"])?;
        v::text(row, "payCode", 0, if index == 0 { 100 } else { 2000 })?;
        for key in ["hours", "totalHours"] {
            let hours = row.get(key).ok_or_else(invalid)?;
            ensure(
                hours.is_null() || hours.as_f64().is_some_and(|h| h >= 0.),
                "invalid_pay_rows",
                400,
            )?;
        }
    }
    Ok(())
}

pub fn validate_workforce(value: &Value) -> Result<()> {
    v::fields(
        value,
        &[
            "employees",
            "timecards",
            "sources",
            "contacts",
            "collectedAt",
            "from",
            "to",
        ],
    )?;
    v::date(s(value, "from"))?;
    v::date(s(value, "to"))?;
    ensure(s(value, "from") <= s(value, "to"), "invalid_period", 400)?;
    ensure(
        dispatch_core::db::millis(s(value, "collectedAt")).is_some(),
        "invalid_collection_time",
        400,
    )?;
    let employees = value["employees"]
        .as_array()
        .ok_or_else(|| Error::new("invalid_workforce", 400))?;
    let timecards = value["timecards"]
        .as_array()
        .ok_or_else(|| Error::new("invalid_workforce", 400))?;
    ensure(
        employees.len() <= 5000 && timecards.len() <= 160000,
        "invalid_workforce",
        400,
    )?;
    let mut codes = HashSet::new();
    for e in employees {
        v::fields(
            e,
            &[
                "code",
                "name",
                "department",
                "position",
                "station",
                "active",
            ],
        )?;
        v::code(s(e, "code"))?;
        v::text(e, "name", 1, 200)?;
        for k in ["department", "position", "station"] {
            v::text(e, k, 0, 200)?;
        }
        v::boolean(e, "active")?;
        ensure(codes.insert(s(e, "code")), "duplicate_employee", 400)?;
    }
    let mut days = HashSet::new();
    for t in timecards {
        v::fields(
            t,
            &[
                "employeeCode",
                "date",
                "hours",
                "status",
                "punches",
                "payRows",
            ],
        )?;
        if let Some(rows) = t.get("payRows") {
            validate_pay_rows(rows)?;
        }
        v::date(s(t, "date"))?;
        v::text(t, "status", 0, 200)?;
        ensure(
            t["hours"]
                .as_f64()
                .is_some_and(|h| (0.0..=48.0).contains(&h)),
            "invalid_hours",
            400,
        )?;
        ensure(
            codes.contains(s(t, "employeeCode"))
                && s(t, "date") >= s(value, "from")
                && s(t, "date") <= s(value, "to"),
            "timecard_identity_mismatch",
            400,
        )?;
        ensure(
            days.insert((s(t, "employeeCode"), s(t, "date"))),
            "duplicate_timecard",
            400,
        )?;
        let punches = t["punches"]
            .as_array()
            .ok_or_else(|| Error::new("invalid_punches", 400))?;
        ensure(punches.len() <= 64, "invalid_punches", 400)?;
        for p in punches {
            v::fields(p, &["in", "out", "hours", "inKind", "outKind"])?;
            for (key, kinds) in [
                ("inKind", ["IN DAY", "IN LUNCH"]),
                ("outKind", ["OUT LUNCH", "OUT DAY"]),
            ] {
                if !p[key].is_null() {
                    v::choice(p, key, &kinds)?;
                }
            }
            for k in ["in", "out"] {
                if !p[k].is_null() {
                    v::text(p, k, 0, 64)?;
                }
            }
            ensure(
                p["hours"].is_null()
                    || p["hours"]
                        .as_f64()
                        .is_some_and(|h| (0.0..=48.0).contains(&h)),
                "invalid_hours",
                400,
            )?;
        }
    }
    ensure(
        ["sources", "contacts"]
            .iter()
            .all(|list| value.get(list).is_none_or(Value::is_array)),
        "invalid_workforce",
        400,
    )?;
    let mut reached = HashSet::new();
    for contact in contacts(value) {
        v::fields(contact, &["employeeCode", "phone", "email"])?;
        v::text(contact, "phone", 0, LONGEST_PHONE)?;
        v::text(contact, "email", 0, 254)?;
        ensure(
            codes.contains(s(contact, "employeeCode"))
                && reached.insert(s(contact, "employeeCode")),
            "contact_mismatch",
            400,
        )?;
    }
    let mut linked = HashSet::new();
    for source in sources(value) {
        v::fields(source, &["employeeCode", "periodKey", "url"])?;
        v::text(source, "periodKey", 1, 200)?;
        v::source_url(s(source, "url"))?;
        ensure(
            codes.contains(s(source, "employeeCode")) && linked.insert(s(source, "employeeCode")),
            "timecard_source_mismatch",
            400,
        )?;
    }
    Ok(())
}
/// Collections from before links were retained, and fixtures, carry none.
pub fn sources(value: &Value) -> &[Value] {
    value["sources"].as_array().map_or(&[], Vec::as_slice)
}
/// How to reach the employees whose own records were read: none for a collection from Paycom's
/// pages, or for those whose records an earlier collection of the day read.
pub fn contacts(value: &Value) -> &[Value] {
    value["contacts"].as_array().map_or(&[], Vec::as_slice)
}
/// A missing date preserves scheduled/current-period collection behavior.
pub fn collection_date(request: &Value, timezone: &str) -> Result<Option<jiff::civil::Date>> {
    v::fields(request, &["date"])?;
    let Some(value) = request.get("date") else {
        return Ok(None);
    };
    let value = value
        .as_str()
        .ok_or_else(|| Error::new("invalid_date", 400))?;
    let date = dispatch_core::foundation::clock::date(value)?;
    let tz = dispatch_core::foundation::clock::zone(timezone)?;
    ensure(
        date.to_string() == value
            && value >= "2000-01-01"
            && date <= dispatch_core::foundation::clock::today(&tz),
        "invalid_date",
        400,
    )?;
    Ok(Some(date))
}
