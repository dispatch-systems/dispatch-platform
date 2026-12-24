//! A timecard collection read through Paycom's API: the roster from its employee directory,
//! each employee's position and how to reach them from their record, and their cards from their
//! punch history. It brings what a collection read from Paycom's pages brings, in the same
//! shape, and the contacts beside it.
use super::{
    EmployeeSync, EmployeeTimecardPeriod, JOB_KIND, PERIOD_DAYS, PeriodSync, collect::source_url,
    collection_date, punches, roster::with_known_employees, validate_workforce,
    validation::LONGEST_PHONE,
};
use crate::{
    codes,
    connection::rest::{Client, unreadable},
};
use dispatch_core::{
    Error, Result,
    collection::browser::Run,
    db::{self, s},
    ensure,
    foundation::{clock, validate as v},
    manifest::registry,
};
use jiff::ToSpan;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
};

/// How many employees are read at once. The client paces the requests themselves.
const LANES: usize = 4;
/// How many of those who punched have their punches audited, each time a period is read.
const AUDITED: usize = 20;
/// The directory's active people, and those on leave, who are still the DSP's.
const ACTIVE: &str = "api/v1/employeedirectory?eestatus=A";
const ON_LEAVE: &str = "api/v1/employeedirectory?eestatus=V";
/// The labor allocation category that holds an employee's delivery station, by its name.
const STATION: &str = "Delivery Station Code";

/// Where a collection reads from, as connecting found it.
pub(crate) struct Source<'a> {
    pub client: &'a Client,
    /// Which labor allocation category holds the delivery station.
    pub station: usize,
    /// The first day of one of the DSP's pay periods.
    pub anchor: Date,
    /// Paycom's site, where a timecard's link opens.
    pub site: &'a str,
}

/// Whether an employee code is one a request's path may carry.
pub(crate) fn path_code(code: &str) -> bool {
    (1..=32).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// The address of an employee's punches between two times, in seconds since the epoch.
pub(crate) fn punch_history(code: &str, from: i64, to: i64) -> String {
    format!("api/v1/employee/{code}/punchhistory?startdate={from}&enddate={to}")
}
/// The address of an audit of an employee's punches as they stand between two times, in
/// seconds since the epoch.
pub(crate) fn punch_audit(code: &str, from: i64, to: i64) -> String {
    format!("api/v1/employee/{code}/punchaudit?startdate={from}&enddate={to}&audittype=active")
}

/// Which of the client's labor allocation categories is the delivery station's.
pub(crate) fn station_category(rows: &[Value]) -> Option<usize> {
    rows.iter()
        .find(|row| s(row, "catdesc").trim() == STATION)
        .and_then(|row| {
            row["catcode"]
                .as_u64()
                .or_else(|| s(row, "catcode").trim().parse().ok())
        })
        .map(|category| category as usize)
        .filter(|category| (1..=20).contains(category))
}

/// The pay period `date` falls in, counted in fortnights from `anchor`.
pub(crate) fn period_of(anchor: Date, date: Date) -> EmployeeTimecardPeriod {
    let start = anchor
        + (i64::from((date - anchor).get_days()).div_euclid(PERIOD_DAYS) * PERIOD_DAYS).days();
    EmployeeTimecardPeriod {
        from: start.to_string(),
        to: (start + (PERIOD_DAYS - 1).days()).to_string(),
    }
}

/// One employee as the roster keeps them, from their row of the directory. Their position
/// comes from their own record.
pub(crate) fn employee(row: &Value, station: usize) -> Result<Value> {
    let code = s(row, "eecode");
    ensure(path_code(code), codes::API_UNREADABLE.as_str(), 502)?;
    let name = match s(row, "eename").trim() {
        "" => format!(
            "{} {}",
            s(row, "firstname").trim(),
            s(row, "lastname").trim()
        ),
        name => name.to_owned(),
    };
    ensure(
        !name.trim().is_empty() && row["deptdesc"].is_string(),
        codes::API_UNREADABLE.as_str(),
        502,
    )?;
    Ok(json!({
        "code": code,
        "name": name.trim(),
        "department": row["deptdesc"],
        "position": "",
        "station": s(row, &format!("cat{station}")),
        "active": true,
    }))
}

/// An employee's position, from their record.
pub(crate) fn position(record: &Value) -> &str {
    match s(record, "position").trim() {
        "" => s(record, "position_title").trim(),
        position => position,
    }
}

/// How to reach an employee, from their record: a number Paycom says is a cell phone's, and
/// their own email address before the one they work by. Nothing else of the record is read, and
/// one of these Paycom doesn't have, or has only text that can't be one for, is empty.
pub(crate) fn contact(code: &str, record: &Value) -> Value {
    /// The type of a cell phone's number, in Paycom's guide.
    const CELL: f64 = 2.;
    let phone = ["primary_phone", "secondary_phone"]
        .into_iter()
        .filter(|phone| punches::number(&record[format!("{phone}_type")]) == Some(CELL))
        .map(|phone| written(&record[phone]))
        .find(|number| (1..=LONGEST_PHONE).contains(&number.chars().count()));
    let email = ["personal_email", "work_email"]
        .into_iter()
        .find_map(|email| v::email(record, email).ok());
    json!({"employeeCode":code,"phone":phone.unwrap_or_default(),"email":email.unwrap_or_default()})
}
/// A field Paycom sends as text or as a number, as its text.
fn written(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

/// The start of `date` where the DSP is, in seconds since the epoch.
fn midnight(zone: &TimeZone, date: Date) -> Result<i64> {
    clock::instant(zone, date.at(0, 0, 0, 0))
        .map(|at| at / 1000)
        .ok_or_else(|| Error::new("invalid_period", 400))
}

/// The punches a period's cards are made from, as two times in seconds since the epoch: the
/// period's, with the whole day before it and the whole day after. A card takes its shift's
/// punches from the day after it began, so the last day's shift is read to its end, and a
/// shift that began the evening before brings its IN DAY, which keeps its punches off the
/// first day's card.
pub(crate) fn window(zone: &TimeZone, period: &EmployeeTimecardPeriod) -> Result<(i64, i64)> {
    let start = period.start()?;
    Ok((
        midnight(zone, start - 1.days())?,
        midnight(zone, start + (PERIOD_DAYS + 1).days())?,
    ))
}

/// An employee's cards for `period`.
async fn cards(
    source: &Source<'_>,
    zone: &TimeZone,
    code: &str,
    period: &EmployeeTimecardPeriod,
) -> Result<Vec<Value>> {
    ensure(path_code(code), "invalid_input", 400)?;
    let (from, to) = window(zone, period)?;
    let rows = source.client.all(&punch_history(code, from, to)).await?;
    punches::cards(&rows, code, period, zone)
}

/// Refuses a client that has Paycom round its punches: its timecard totals other times than
/// the punch history gives, so the hours of `timecards` would be wrong. The punch audit alone
/// gives both times, and is asked about some of those who punched.
async fn unrounded(
    source: &Source<'_>,
    zone: &TimeZone,
    period: &EmployeeTimecardPeriod,
    timecards: &[Value],
) -> Result<()> {
    let mut punched = timecards
        .iter()
        .filter(|card| {
            card["punches"]
                .as_array()
                .is_some_and(|all| !all.is_empty())
        })
        .map(|card| s(card, "employeeCode"))
        .collect::<Vec<_>>();
    punched.dedup();
    punched.truncate(AUDITED);
    if punched.is_empty() {
        return Ok(());
    }
    let (from, to) = window(zone, period)?;
    let mut audits = Vec::with_capacity(punched.len());
    for group in punched.chunks(LANES) {
        let read = group.iter().map(|code| async move {
            source
                .client
                .get(&punch_audit(code, from, to))
                .await?
                .rows()
        });
        for audit in futures_util::future::join_all(read).await {
            audits.push(audit?);
        }
    }
    let mut listed = Vec::new();
    for audit in &audits {
        listed.extend(punches::audited(audit)?);
    }
    ensure(
        !punches::rounded(&listed)?,
        codes::PUNCHES_ROUNDED.as_str(),
        409,
    )
}

/// What the feature that keeps timecards already holds for the job's DSP.
async fn kept(run: &Run<'_>, question: Value) -> Result<Value> {
    let (job, owner) = (run.job.to_owned(), run.owner.to_owned());
    run.state
        .read(move |store| {
            let dsp = store.guard(&job, &owner)?;
            registry().keeper(JOB_KIND).kept(store, &dsp.id, &question)
        })
        .await
}

async fn kept_employees(run: &Run<'_>, question: Value) -> Result<Vec<Value>> {
    match kept(run, question).await? {
        Value::Array(employees) => Ok(employees),
        _ => Err(Error::new("invalid_workforce", 502)),
    }
}

fn workforce(
    source: &Source<'_>,
    employees: Vec<Value>,
    timecards: Vec<Value>,
    contacts: Vec<Value>,
    period: &EmployeeTimecardPeriod,
) -> Result<Value> {
    let key = period.provider_period()?;
    let sources = employees
        .iter()
        .map(|employee| {
            json!({"employeeCode":employee["code"],"periodKey":key["key"],
                "url":source_url(source.site, employee, &key)})
        })
        .collect::<Vec<_>>();
    let mut data = json!({"employees":employees,"timecards":timecards,"sources":sources,
        "from":period.from,"to":period.to,"collectedAt":db::iso()});
    if !contacts.is_empty() {
        data["contacts"] = json!(contacts);
    }
    validate_workforce(&data)?;
    Ok(data)
}

/// Collects what the job asks for: one employee's period, or everyone's.
pub(crate) async fn collect(source: &Source<'_>, run: &Run<'_>) -> Result<Value> {
    run.metrics.method("api");
    let zone = clock::zone(run.timezone)?;
    if let Some(scope) = EmployeeSync::parse(run.request)? {
        // Timecard keeps the employee the sync reads.
        let employee = kept(run, json!({"employeeCode":scope.employee_code})).await?;
        let code = s(&employee, "code").to_owned();
        v::code(&code)?;
        run.progress(20, format!("Reading timecard for {code}"))
            .await?;
        let period = scope.period();
        let timecards = cards(source, &zone, &code, &period).await?;
        unrounded(source, &zone, &period, &timecards).await?;
        return workforce(source, vec![employee], timecards, Vec::new(), &period);
    }
    let scope = PeriodSync::parse(run.request)?;
    let period = match &scope {
        Some(scope) => {
            scope.date(run.timezone)?;
            scope.period()
        }
        None => period_of(
            source.anchor,
            collection_date(run.request, run.timezone)?.unwrap_or_else(|| clock::today(&zone)),
        ),
    };
    let held = Held {
        known: match &scope {
            // Known people the directory leaves out still get their period read.
            Some(_) => kept_employees(run, json!({"allEmployees":true})).await?,
            None => Vec::new(),
        },
        positions: kept_employees(run, json!({"rosterOfToday":true}))
            .await?
            .iter()
            .map(|employee| {
                (
                    s(employee, "code").to_owned(),
                    s(employee, "position").to_owned(),
                )
            })
            .collect(),
    };
    run.progress(10, "Reading employee roster".into()).await?;
    let data = everyone(source, &zone, &period, &held, |done, total| {
        run.progress(
            10 + (80 * done / total) as i64,
            format!("Reading timecards ({done} of {total})"),
        )
    })
    .await?;
    let timecards = data["timecards"].as_array().map_or(&[][..], Vec::as_slice);
    unrounded(source, &zone, &period, timecards).await?;
    if let Some(scope) = scope {
        scope.validate_capture(&data)?;
    }
    Ok(data)
}

/// What is already kept that a collection of everyone goes by.
#[derive(Default)]
pub(crate) struct Held {
    /// People to read whether or not the directory still lists them.
    pub known: Vec<Value>,
    /// The positions read earlier today, by employee code: each record is read once a day.
    pub positions: BTreeMap<String, String>,
}

/// The directory's two lists as one, everyone active before those on leave. Someone whose leave
/// begins between the two reads is on both, and is one person. A list that repeats someone
/// itself is refused: a row moved between its pages as they were read, and another was missed.
pub(crate) fn directory(active: Vec<Value>, on_leave: Vec<Value>) -> Result<Vec<Value>> {
    let codes = |rows: &[Value]| -> BTreeSet<String> {
        rows.iter().map(|row| s(row, "eecode").to_owned()).collect()
    };
    let working = codes(&active);
    let whole = working.len() == active.len() && codes(&on_leave).len() == on_leave.len();
    let mut listed = active;
    listed.extend(
        on_leave
            .into_iter()
            .filter(|row| !working.contains(s(row, "eecode"))),
    );
    ensure(
        whole && !working.is_empty() && listed.len() <= 5000,
        "roster_not_complete",
        409,
    )?;
    Ok(listed)
}

/// Everyone's cards for `period`: the directory's roster, with the known people it leaves
/// out, read a few at a time. `progress` hears how many of them are read after each few.
pub(crate) async fn everyone<F, Fut>(
    source: &Source<'_>,
    zone: &TimeZone,
    period: &EmployeeTimecardPeriod,
    held: &Held,
    mut progress: F,
) -> Result<Value>
where
    F: FnMut(usize, usize) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let active = source.client.all(ACTIVE).await?;
    let directory = directory(active, source.client.all(ON_LEAVE).await?)?;
    let mut employees = directory
        .iter()
        .map(|row| employee(row, source.station))
        .collect::<Result<Vec<_>>>()?;
    let listed = employees.len();
    employees = with_known_employees(employees, &held.known, &period.provider_period()?)?;
    let mut timecards = Vec::with_capacity(employees.len() * PERIOD_DAYS as usize);
    let mut contacts = Vec::new();
    let total = employees.len();
    for (lane, group) in employees.chunks_mut(LANES).enumerate() {
        let first = lane * LANES;
        let read = group.iter().enumerate().map(|(index, employee)| {
            let code = s(employee, "code").to_owned();
            async move {
                // An employee the directory lists has a record, read unless it was earlier
                // today; one known from before keeps the position they were last collected
                // with.
                let (position, contact) = if let Some(position) = held.positions.get(&code) {
                    (Some(position.clone()), None)
                } else if first + index < listed {
                    let record = source
                        .client
                        .get(&format!("api/v1/employee/{code}"))
                        .await?
                        .rows()?;
                    let record = record.first().ok_or_else(unreadable)?;
                    (
                        Some(position(record).to_owned()),
                        Some(contact(&code, record)),
                    )
                } else {
                    (None, None)
                };
                let cards = cards(source, zone, &code, period).await?;
                Ok::<_, Error>((position, contact, cards))
            }
        });
        let results = futures_util::future::join_all(read).await;
        for (employee, result) in group.iter_mut().zip(results) {
            let (position, contact, cards) = result?;
            if let Some(position) = position {
                employee["position"] = json!(position);
            }
            contacts.extend(contact);
            timecards.extend(cards);
        }
        progress((first + group.len()).min(total), total).await?;
    }
    workforce(source, employees, timecards, contacts, period)
}

#[cfg(test)]
#[path = "../../tests/backend/collections/timecards/api.rs"]
mod tests;
