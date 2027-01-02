//! Read the window and overnight carryover once for the whole roster. No collection or per-driver
//! queries. The response holds punch facts, never a cached countdown.
use super::punches::{
    DailyRead, DailySource,
    assessment::{WorkState, paycom_day, segments},
    daily_sources,
};
use crate::{
    api::work_hours::{WorkAssignment, WorkDriver, WorkHours, WorkIssue},
    backend::settings::{Listing, ROSTER, driver_departments},
};
use dispatch_core::{
    Result,
    db::{Store, s},
    foundation::clock,
    manifest::people::{Everyone, PersonRole, Source},
};
use dispatch_paycom::timecards::PayRow;
use dispatch_shifts_contract::{self as shifts, Kind, Shift};
use jiff::{ToSpan, civil::Date, tz::TimeZone};
use std::collections::BTreeMap;

pub(crate) const CACHED: &str = "timecard.work_hours";
const LIMIT: i32 = 60 * 60;

struct Driver {
    row: WorkDriver,
    codes: Vec<String>,
    carry: Option<i32>,
}
impl Driver {
    fn new(id: String, name: String, codes: Vec<String>) -> Self {
        Self {
            row: WorkDriver {
                id,
                name,
                assignment: None,
                shift_start: None,
                shift_end: None,
                days: [None; 7],
                issue: None,
                clock_in: None,
                clock_out: None,
                running_since: None,
                deadline: None,
            },
            codes,
            carry: Some(0),
        }
    }

    fn assign(&mut self, shift: &Shift) {
        let row = &mut self.row;
        match shift.kind {
            Kind::Working => {
                // One row per person, even on a split shift. Until punches say otherwise,
                // plan for continuous work from the earliest start to the latest end.
                let start = shift.start_minute as i32;
                let end = shift.end_minute as i32;
                row.assignment = Some(WorkAssignment::Working);
                row.shift_start = Some(row.shift_start.map_or(start, |at| at.min(start)));
                row.shift_end = Some(row.shift_end.map_or(end, |at| at.max(end)));
            }
            Kind::Backup if row.assignment != Some(WorkAssignment::Working) => {
                row.assignment = Some(WorkAssignment::Backup);
            }
            Kind::Off if row.assignment.is_none() => row.assignment = Some(WorkAssignment::Off),
            _ => {}
        }
    }
}

fn add_shifts(
    drivers: &mut BTreeMap<String, Driver>,
    everyone: &Everyone,
    source: Source,
    shifts: &[Shift],
) {
    for shift in shifts.iter().filter(|s| s.published) {
        let driver = if let Some(person) = everyone.holding(source, &shift.driver_id) {
            let Some(driver) = drivers.get_mut(&person.code) else {
                continue;
            };
            driver
        } else {
            // A scheduled driver must remain visible while Driver Match is catching up.
            // Never infer an employee ID from a name.
            let id = format!("shift:{}", shift.driver_id);
            drivers.entry(id.clone()).or_insert_with(|| {
                Driver::new(
                    id,
                    shift
                        .driver_name
                        .clone()
                        .unwrap_or_else(|| "Unknown driver".into()),
                    vec![],
                )
            })
        };
        driver.assign(shift);
    }
}

pub(crate) fn read(
    db: &Store,
    dsp: &str,
    everyone: &Everyone,
    today: Date,
    zone: &TimeZone,
    schedules: bool,
) -> Result<WorkHours> {
    let date = today.to_string();
    let mut drivers = BTreeMap::new();
    for person in everyone.iter().filter(|p| p.role == PersonRole::Driver) {
        let codes = person.ids_of(dispatch_paycom::SOURCE).to_vec();
        drivers.insert(
            person.code.clone(),
            Driver::new(person.code.clone(), person.name.clone(), codes),
        );
    }
    // A build without a directory, or a new employee not matched yet, can still show
    // the Paycom roster. Never list a merged driver's earlier employee IDs separately.
    let listing: Listing = dispatch_core::settings::read(db, dsp, &ROSTER)?;
    let departments = driver_departments(db, dsp)?;
    let payroll = db.collector(dsp, dispatch_paycom::PROVIDER)?;
    for (code, name, department, station) in payroll.query_as::<(String, String, String, String)>(
        "SELECT code,name,department,station FROM employees WHERE active=1 \
         AND publication_id=(SELECT id FROM publications WHERE active=1)",
        [],
    )? {
        if everyone.holding(dispatch_paycom::SOURCE, &code).is_none()
            && listing.lists(&department, &station)
            && departments
                .as_ref()
                .is_none_or(|list| list.contains(&department))
        {
            let id = format!("employee:{code}");
            drivers.insert(
                id.clone(),
                Driver::new(
                    id,
                    dispatch_core::foundation::names::display(&name),
                    vec![code],
                ),
            );
        }
    }
    drop(payroll);
    let mut schedule_available = false;
    if schedules
        && let Some(reader) = shifts::for_dsp(db, dsp)?
        && let Some(day) = reader.day(db, dsp, &date)?
    {
        add_shifts(&mut drivers, everyone, reader.source(), &day.shifts);
        schedule_available = true;
    }

    // The preceding card can include time after midnight on the first date in the window.
    let from = (today - 7.days()).to_string();
    let sources = daily_sources(db, dsp, &from, &date, None, DailyRead::WorkHours)?;
    let collected_at = sources
        .get(&date)
        .and_then(|source| source.collected_at.clone());
    for (index, (day, mut source)) in sources.into_iter().enumerate() {
        let published = source
            .publication
            .as_ref()
            .and_then(|p| read_day(s(p, "collected_at"), zone));
        for driver in drivers.values_mut() {
            if driver.codes.is_empty() {
                driver.row.issue = Some(WorkIssue::Unmatched);
                continue;
            }
            let worked = work_on(
                driver,
                &mut source,
                &day,
                published.as_deref(),
                index == 7,
                zone,
            )?;
            if index > 0 {
                driver.row.days[index - 1] = worked;
            }
        }
    }
    Ok(WorkHours {
        date,
        schedule_available,
        clock_changes: clock_changes(today, zone),
        collected_at,
        drivers: drivers.into_values().map(|driver| driver.row).collect(),
    })
}

fn wall_minute(today: Date, zone: &TimeZone, at: i64) -> i32 {
    let local = clock::local(zone, at);
    (local.date() - today).get_days() * 1440
        + i32::from(local.hour()) * 60
        + i32::from(local.minute())
}

// A start late today can be followed by up to 60 hours. Include a day's margin for
// zone offsets at each end. Ordinarily there are no transitions to send.
fn clock_changes(today: Date, zone: &TimeZone) -> Vec<(i32, i32)> {
    const DAY: i64 = 86_400_000;
    let midnight = clock::utc(today.at(0, 0, 0, 0));
    let start = jiff::Timestamp::from_millisecond(midnight - DAY).unwrap();
    zone.following(start)
        .map(|change| change.timestamp().as_millisecond())
        .take_while(|at| *at < midnight + 5 * DAY)
        .filter_map(|at| {
            let before = wall_minute(today, zone, at - 60_000) + 1;
            let after = wall_minute(today, zone, at);
            (before != after && before.max(after) > 0).then_some((before, after))
        })
        .collect()
}

fn read_day(at: &str, zone: &TimeZone) -> Option<String> {
    Some(zone.to_datetime(at.parse().ok()?).date().to_string())
}

// Only the verified labels and row layouts can explain an entire punchless day.
// With a bonus Paycom puts the day's total on its last row, beside the bonus's own zero.
fn paid_leave(hours: f64, rows: &[PayRow]) -> bool {
    let (leave, total) = match rows {
        [leave] => (leave, leave.total_hours.or(leave.hours)),
        [leave, bonus]
            if bonus.pay_code == "[LK2] Amazon Look Back Bonus"
                && bonus.hours == Some(0.)
                && leave.total_hours.is_none() =>
        {
            (leave, bonus.total_hours)
        }
        _ => return false,
    };
    leave.pay_code == "[PWR] Paid Time Off Weighted"
        && hours > 0.
        && total == Some(hours)
        && leave.hours.is_none_or(|h| h == hours)
}

fn work_on(
    driver: &mut Driver,
    source: &mut DailySource,
    date: &str,
    published: Option<&str>,
    today: bool,
    zone: &TimeZone,
) -> Result<Option<i32>> {
    let row = &mut driver.row;
    let carry = driver.carry;
    let mut minutes = carry.unwrap_or_default();
    let mut after_midnight = 0;
    let mut covered = false;
    let mut invalid = false;
    for code in &driver.codes {
        let entry = source.work.remove(code);
        if entry.is_none() && !source.roster.contains_key(code) {
            continue;
        }
        let overlay = entry.as_ref().and_then(|entry| entry.overlay_at.as_deref());
        let collected = overlay.and_then(|at| read_day(at, zone));
        let reached = if overlay.is_some() {
            collected.as_deref()
        } else {
            published
        };
        if !today && reached.is_none_or(|at| at <= date) {
            // A previous pay period can end with a still-partial day. A refresh for
            // another employee is not evidence that this employee's day is complete.
            invalid = true;
            row.issue.get_or_insert(WorkIssue::Incomplete);
            continue;
        }
        covered = true;
        let Some(entry) = entry else {
            continue;
        };
        let card = entry.card;
        if card.punches.is_empty()
            && matches!(card.status.as_str(), "Complete" | "No punches")
            && paid_leave(card.hours, &entry.pay_rows)
        {
            continue;
        }
        let day = paycom_day(&card.status, &card.punches);
        if today && let Some(start) = &day.in_day {
            if row.clock_in.is_some() {
                // Two different IDs with punches today cannot establish a single live shift.
                invalid = true;
                row.issue = Some(WorkIssue::Punch);
            }
            row.clock_in = Some(start.minute);
        }
        let Some(work) = segments(&card, &day, zone) else {
            invalid = true;
            row.issue = Some(WorkIssue::Punch);
            continue;
        };
        minutes += work.minutes - work.after_midnight;
        after_midnight += work.after_midnight;
        match work.state {
            WorkState::Outside => {
                if today && let Some(end) = day.out_day {
                    row.clock_out = Some(end.minute);
                }
            }
            WorkState::Working(_) | WorkState::Meal(_) if !today => {
                invalid = true;
                row.issue = Some(WorkIssue::Punch);
            }
            WorkState::Working(start) | WorkState::Meal(start) => {
                if matches!(work.state, WorkState::Working(_)) {
                    row.running_since = Some(start);
                }
                // Until a matching IN LUNCH arrives, give no credit for an unconfirmed break.
                if let Some(prior) = row.days[..6].iter().copied().sum::<Option<i32>>() {
                    let left = (LIMIT - prior - minutes).max(0);
                    row.deadline = Some(wall_minute(
                        clock::date(date)?,
                        zone,
                        (start + i64::from(left)) * 60_000,
                    ));
                }
            }
        }
    }
    if !today && !covered {
        invalid = true;
        row.issue.get_or_insert(WorkIssue::Incomplete);
    }
    driver.carry = (!invalid).then_some(after_midnight);
    if today && row.issue.is_some() {
        row.deadline = None;
    }
    Ok((!invalid && carry.is_some()).then_some(minutes))
}

#[cfg(test)]
#[path = "../tests/backend/work_hours.rs"]
mod tests;
