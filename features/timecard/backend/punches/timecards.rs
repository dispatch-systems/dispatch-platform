//! Employee timecards: calendar navigation and explicitly scoped collections.
use super::{cards, sync::synced_cards};
use crate::api::types::{EmployeeTimecardResponse, Timecard};
use dispatch_core::{
    Error, Result,
    db::{Store, boolean, millis, s},
    ensure,
    foundation::{clock, names::display, validate as v, wire::invalid_record},
};
use dispatch_paycom::{
    self as paycom,
    timecards::{EmployeeTimecardPeriod, PERIOD_DAYS, period_of},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::borrow::Cow;

/// An employee's latest pay period, found through the employees' code index.
const LATEST: &str = "SELECT p.period_from,p.period_to FROM publications p \
    JOIN employees e ON e.publication_id=p.id WHERE e.code=? \
    ORDER BY p.period_to DESC,p.period_from DESC LIMIT 1";
/// The newest pay period any collection reached.
const NEWEST: &str = "SELECT period_from,period_to FROM publications \
    ORDER BY period_to DESC,period_from DESC LIMIT 1";

const EARLIEST_DATE: &str = "2000-01-01";

/// The newest pay period any collection reached, as `{from, to}`; null before the first.
pub(crate) fn latest_period(store: &Store, id: &str) -> Result<Value> {
    let latest = store
        .collector(id, paycom::PROVIDER)?
        .one_as::<EmployeeTimecardPeriod>(NEWEST, [])?;
    Ok(latest.map_or(Value::Null, |period| json!(period)))
}

/// The pay period `date` falls in, counted from the newest any collection reached, whether or not
/// one has reached it yet; none before the first collection.
pub(crate) fn period_holding(
    store: &Store,
    id: &str,
    date: &str,
) -> Result<Option<EmployeeTimecardPeriod>> {
    let date = clock::date(date)?;
    store
        .collector(id, paycom::PROVIDER)?
        .one_as::<EmployeeTimecardPeriod>(NEWEST, [])?
        .map(|newest| Ok(period_of(newest.start()?, date)))
        .transpose()
}

/// A period on or before `latest`, a whole number of pay periods back, and not before 2000.
fn check_period(latest: &EmployeeTimecardPeriod, period: &EmployeeTimecardPeriod) -> Result<()> {
    let offset = i64::from((latest.start()? - period.start()?).get_days());
    ensure(
        period.from.as_str() >= EARLIEST_DATE && offset >= 0 && offset % PERIOD_DAYS == 0,
        "invalid_period",
        400,
    )
}

pub(crate) fn timecard_period(
    store: &Store,
    id: &str,
    code: Option<&str>,
    date: Option<&str>,
    requested: Option<&EmployeeTimecardPeriod>,
) -> Result<EmployeeTimecardPeriod> {
    if let Some(code) = code {
        v::code(code)?;
    }
    let db = store.collector(id, paycom::PROVIDER)?;
    let latest = if let Some(code) = code {
        db.one_as::<EmployeeTimecardPeriod>(LATEST, [code])?
    } else {
        db.one_as::<EmployeeTimecardPeriod>(NEWEST, [])?
    }
    .ok_or_else(|| Error::new("timecard_period_unavailable", 404))?;
    let period = if let Some(date) = date {
        v::date(date)?;
        let day: jiff::civil::Date = date.parse().map_err(|_| Error::new("invalid_date", 400))?;
        period_of(latest.start()?, day)
    } else {
        requested.unwrap_or(&latest).clone()
    };
    check_period(&latest, &period)?;
    Ok(period)
}

fn latest_employee(store: &Store, id: &str, code: &str) -> Result<Value> {
    v::code(code)?;
    let mut employee = store
        .collector(id, paycom::PROVIDER)?
        .one(
            "SELECT e.code,e.name,e.department,e.position,e.station,e.active,\
             p.period_from,p.period_to,p.id,p.collected_at \
             FROM employees e JOIN publications p ON p.id=e.publication_id \
             WHERE e.code=? ORDER BY p.period_to DESC,p.period_from DESC,\
             p.collected_at DESC,p.rowid DESC LIMIT 1",
            [code],
        )?
        .ok_or_else(|| Error::new("employee_not_found", 404))?;
    boolean(&mut employee, &["active"]);
    Ok(employee)
}

pub(crate) fn paycom_employee(store: &Store, id: &str, code: &str) -> Result<Value> {
    let mut employee = latest_employee(store, id, code)?;
    let fields = employee.as_object_mut().unwrap();
    for key in ["period_from", "period_to", "id", "collected_at"] {
        fields.remove(key);
    }
    Ok(employee)
}

/// Unfiltered, DSP-local metadata for every known employee, including older rosters.
pub(crate) fn known_paycom_employees(store: &Store, id: &str) -> Result<Vec<Value>> {
    let mut employees = store.collector(id, paycom::PROVIDER)?.all(
        "WITH newest AS (SELECT e.code,e.name,e.department,e.position,e.station,e.active, \
         row_number() OVER (PARTITION BY e.code COLLATE NOCASE ORDER BY p.period_to DESC, \
         p.period_from DESC,p.collected_at DESC,p.rowid DESC) ordinal \
         FROM employees e JOIN publications p ON p.id=e.publication_id) \
         SELECT code,name,department,position,station,active FROM newest WHERE ordinal=1 ORDER BY code",
        [],
    )?;
    ensure(employees.len() <= 5000, "invalid_workforce", 502)?;
    for employee in &mut employees {
        boolean(employee, &["active"]);
    }
    Ok(employees)
}
/// The active people on the roster collected last, whichever its period, by code and position,
/// when that was today where the DSP is; else nobody.
pub(crate) fn roster_of_today(store: &Store, id: &str) -> Result<Vec<Value>> {
    let zone = clock::zone(&store.find_dsp(id)?.timezone)?;
    let db = store.collector(id, paycom::PROVIDER)?;
    let last: Option<(String, String)> = db.one_as(
        "SELECT id,collected_at FROM publications ORDER BY collected_at DESC,rowid DESC LIMIT 1",
        [],
    )?;
    match last {
        Some((publication, at))
            if millis(&at).is_some_and(|at| clock::day(&zone, at) == clock::today(&zone)) =>
        {
            db.all(
                "SELECT code,position FROM employees WHERE publication_id=? AND active=1",
                [publication],
            )
        }
        _ => Ok(Vec::new()),
    }
}
pub(crate) fn employee_timecard(
    store: &Store,
    id: &str,
    code: &str,
    requested: Option<&EmployeeTimecardPeriod>,
) -> Result<EmployeeTimecardResponse> {
    read_employee_timecard(store, id, code, requested, None)
}

/// The employee GET already has the DSP from this same read under the platform lock.
pub(crate) fn read_employee_timecard(
    store: &Store,
    id: &str,
    code: &str,
    requested: Option<&EmployeeTimecardPeriod>,
    timezone: Option<&str>,
) -> Result<EmployeeTimecardResponse> {
    let mut employee = latest_employee(store, id, code)?;
    let db = store.collector(id, paycom::PROVIDER)?;
    let date = |key: &str| {
        employee[key]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(invalid_record)
    };
    let latest = EmployeeTimecardPeriod {
        from: date("period_from")?,
        to: date("period_to")?,
    };
    let period = requested.unwrap_or(&latest);
    check_period(&latest, period)?;
    // Historical cards use their own publication but still show the latest employee.
    let historical;
    let publication = if period == &latest {
        Some(&employee)
    } else {
        historical = db.one(
            "SELECT p.id,p.collected_at FROM publications p JOIN employees e ON e.publication_id=p.id \
             WHERE e.code=? AND p.period_from=? AND p.period_to=? \
             ORDER BY p.collected_at DESC,p.rowid DESC LIMIT 1",
            params![code, period.from, period.to],
        )?;
        historical.as_ref()
    };
    let mut collected_at = publication.map(|p| s(p, "collected_at").to_owned());
    let mut timecards = if let Some(p) = publication {
        cards(
            &db,
            "SELECT t.employee_code employeeCode,t.date,t.hours,t.status,t.punches,u.url \
             sourceUrl FROM timecards t LEFT JOIN timecard_sources u ON \
             u.publication_id=t.publication_id AND u.employee_code=t.employee_code \
             WHERE t.publication_id=? AND t.employee_code=? ORDER BY t.date DESC",
            [s(p, "id"), code],
        )?
    } else {
        vec![]
    };
    if let Some(sync) = db.one(
        "SELECT data,collected_at FROM employee_timecard_syncs WHERE employee_code=? \
         AND period_from=? AND period_to=? AND collected_at>=?",
        params![
            code,
            period.from,
            period.to,
            collected_at.as_deref().unwrap_or("")
        ],
    )? {
        timecards = synced_cards(&serde_json::from_str::<Value>(s(&sync, "data"))?);
        timecards.sort_by(|a, b| s(b, "date").cmp(s(a, "date")));
        collected_at = Some(s(&sync, "collected_at").to_owned());
    }
    employee["name"] = json!(display(s(&employee, "name")));
    let previous = period.shift(-1)?;
    let job = store.latest_job_requesting(
        id,
        paycom::timecards::JOB_KIND,
        &[
            ("employeeCode", code),
            ("from", period.from.as_str()),
            ("to", period.to.as_str()),
        ],
    )?;
    let timezone = match timezone {
        Some(zone) => Cow::Borrowed(zone),
        None => Cow::Owned(store.find_dsp(id)?.timezone),
    };
    Ok(EmployeeTimecardResponse {
        employee: serde_json::from_value(employee)?,
        timecards: timecards
            .into_iter()
            .map(|card| Ok(serde_json::from_value::<Timecard>(card)?.assessed(&timezone)))
            .collect::<Result<_>>()?,
        period: period.clone(),
        collected_at,
        previous_period: (previous.from.as_str() >= EARLIEST_DATE).then_some(previous),
        next_period: (period != &latest).then(|| period.shift(1)).transpose()?,
        sync_status: job.map(|job| job.status),
    })
}

#[cfg(test)]
#[path = "../../tests/backend/punches/timecards.rs"]
mod tests;
