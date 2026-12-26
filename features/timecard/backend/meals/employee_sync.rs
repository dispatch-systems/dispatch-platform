//! One immutable employee-period sync: every Paycom employee and every elapsed Cortex day.
use super::sync::{
    meal_sync_discovery, publication_scope, require_connections, required_discovery,
    station_available,
};
use crate::{
    api::employee_sync::{EmployeeSyncSource, EmployeeSyncStatus},
    backend::TimecardStore,
};
use dispatch_core::{
    Result,
    accounts::Asker,
    collection::{
        api::jobs::{JobRow, JobStatus, PublicJob},
        registry::Provider,
    },
    db::Store,
    ensure,
    foundation::clock,
};
use dispatch_cortex::{
    self as cortex,
    discovery::{CollectionRequest, Scope},
    meals::DayRequest,
};
use dispatch_paycom::{
    self as paycom,
    timecards::{EmployeeTimecardPeriod, PERIOD_DAYS, PeriodSync},
};
use jiff::ToSpan;
use rusqlite::params;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

fn prefix(key: &str) -> String {
    format!("employees:{key}:")
}

fn batch_jobs(store: &Store, id: &str, key: &str) -> Result<Vec<JobRow>> {
    let prefix = prefix(key);
    let rows = store.jobs_keyed(id, &prefix, paycom::timecards::JOB_KIND)?;
    Ok(batch_rows(rows, &prefix))
}

fn batch_rows(mut rows: Vec<JobRow>, prefix: &str) -> Vec<JobRow> {
    rows.retain(|row| {
        let suffix = row.idempotency_key.strip_prefix(prefix).unwrap_or("");
        suffix == "paycom"
            || suffix
                .strip_prefix("cortex:")
                .is_some_and(|date| dispatch_core::foundation::validate::date(date).is_ok())
    });
    rows
}

fn batch_period(rows: &[JobRow]) -> Result<Option<EmployeeTimecardPeriod>> {
    rows.iter()
        .find(|row| row.kind.as_str() == paycom::timecards::JOB_KIND)
        .map(|row| {
            let request: Value = serde_json::from_str(&row.request)?;
            let request = PeriodSync::parse(&request)?
                .ok_or_else(|| dispatch_core::Error::new("operation_failed", 500))?;
            Ok(request.period())
        })
        .transpose()
}

/// Prefer scope evidence from the requested period, then fill every missing identity
/// from the tenant's own history. A partially collected period must not omit a station
/// merely because that station has not yet been collected for one of its dates.
fn period_scopes(store: &Store, id: &str, period: &EmployeeTimecardPeriod) -> Result<Vec<Scope>> {
    let db = store.collector(id, cortex::PROVIDER)?;
    let mut rows = db.all(
        "SELECT station,service_area_id,provider,timezone FROM meal_publications \
         WHERE active=1 AND report_date BETWEEN ? AND ? ORDER BY collected_at DESC,id DESC",
        params![period.from, period.to],
    )?;
    rows.extend(db.all(
        "SELECT station,service_area_id,provider,timezone FROM meal_publications \
         WHERE active=1 AND NOT (report_date BETWEEN ? AND ?) ORDER BY collected_at DESC,id DESC",
        params![period.from, period.to],
    )?);
    let mut scopes = BTreeMap::new();
    for row in rows {
        let scope = publication_scope(&row, &period.from);
        scopes
            .entry((
                scope.station.clone(),
                scope.service_area_id.clone(),
                scope.provider.clone(),
            ))
            .or_insert(scope);
    }
    Ok(scopes.into_values().collect())
}

fn scope_available(store: &Store, id: &str, period: &EmployeeTimecardPeriod) -> Result<bool> {
    // period_scopes uses all active publications. The period only sets their priority.
    if store
        .collector(id, cortex::PROVIDER)?
        .one("SELECT 1 FROM meal_publications WHERE active=1 LIMIT 1", [])?
        .is_some()
    {
        return Ok(true);
    }
    let discovery = meal_sync_discovery(store, id, &period.from)?;
    Ok(station_available(&discovery.station))
}

fn summarize(
    store: &Store,
    id: &str,
    provider: Provider,
    jobs: Vec<PublicJob>,
) -> Result<EmployeeSyncSource> {
    let total = jobs.len();
    let completed = jobs
        .iter()
        .filter(|job| job.status == JobStatus::Succeeded)
        .count();
    let failed = jobs
        .iter()
        .filter(|job| job.status == JobStatus::Failed)
        .count();
    let cancelled = jobs
        .iter()
        .filter(|job| job.status == JobStatus::Cancelled)
        .count();
    let progress = if total == 0 {
        0
    } else {
        (jobs
            .iter()
            .map(|job| {
                if job.status == JobStatus::Succeeded {
                    100
                } else {
                    i64::from(job.progress.min(99))
                }
            })
            .sum::<i64>()
            / total as i64) as u8
    };
    Ok(EmployeeSyncSource {
        enabled: store.connection_for(id, provider)?.enabled,
        active: jobs.iter().any(|job| job.status.is_active()),
        total,
        completed,
        failed,
        cancelled,
        progress,
        jobs,
    })
}

enum Batch<'a> {
    Read(Option<&'a str>),
    Enqueue(&'a str),
}

fn status(
    store: &Store,
    id: &str,
    period: &EmployeeTimecardPeriod,
    batch: Batch<'_>,
    rows: Vec<JobRow>,
) -> Result<EmployeeSyncStatus> {
    if !rows.is_empty() {
        ensure(
            batch_period(&rows)?.as_ref() == Some(period),
            "idempotency_conflict",
            409,
        )?;
    }
    // Only a read can skip the name lookups. Enqueue can already have committed
    // its jobs here, and a failure reporting them must still reach the caller.
    let (key, today, dsp) = match batch {
        Batch::Read(key) => {
            let dsp = store.find_dsp(id)?;
            let today = clock::today(&clock::zone(&dsp.timezone)?).to_string();
            (key, today, (!rows.is_empty()).then_some(dsp))
        }
        Batch::Enqueue(key) => (Some(key), store.local_date(id)?, None),
    };
    let mut through = period.to.clone().min(today);
    let mut cortex_rows = Vec::new();
    let mut paycom_rows = Vec::new();
    let mut dates = BTreeSet::new();
    for row in rows {
        if row.kind.as_str() == paycom::timecards::JOB_KIND {
            paycom_rows.push(row);
        } else {
            let value: Value = serde_json::from_str(&row.request)?;
            let request = DayRequest::parse(&value)?
                .ok_or_else(|| dispatch_core::Error::new("operation_failed", 500))?;
            ensure(
                request.date >= period.from
                    && request.date <= period.to
                    && dates.insert(request.date),
                "invalid_stored_record",
                500,
            )?;
            cortex_rows.push(row);
        }
    }
    if let Some(last) = dates.last() {
        through = last.clone();
    }
    let project = |rows| match &dsp {
        Some(dsp) => store.public_jobs_for_dsp(dsp, rows),
        None => store.public_jobs(rows),
    };
    let paycom = summarize(store, id, paycom::PROVIDER, project(paycom_rows)?)?;
    let cortex = summarize(store, id, cortex::PROVIDER, project(cortex_rows)?)?;
    let kinds: Vec<_> = Provider::all().flat_map(Provider::job_kinds).collect();
    let last = through
        .parse::<jiff::civil::Date>()
        .map_err(|_| dispatch_core::Error::new("invalid_date", 400))?;
    let elapsed = i64::from((last - period.start()?).get_days()) + 1;
    let complete = paycom.total == 1
        && cortex.total > 0
        && cortex.total as i64 == elapsed
        && dates.first() == Some(&period.from)
        && paycom.completed == paycom.total
        && cortex.completed == cortex.total;
    Ok(EmployeeSyncStatus {
        period: period.clone(),
        through,
        request_id: key.map(str::to_owned),
        scope_available: scope_available(store, id, period)?,
        active: store.any_active_job(id, &kinds)?,
        complete,
        paycom,
        cortex,
    })
}

pub(crate) fn employee_sync_status(
    store: &Store,
    id: &str,
    period: &EmployeeTimecardPeriod,
    request_id: Option<&str>,
) -> Result<EmployeeSyncStatus> {
    store.timecard_period(id, None, None, Some(period))?;
    let (key, rows) = if let Some(key) = request_id {
        (Some(key.to_owned()), batch_jobs(store, id, key)?)
    } else {
        // Do not use the recent-jobs listing: another busy owner can push a date's job
        // outside its 200-row window while the batch is still relevant.
        let history = store.jobs_keyed(id, "employees:", paycom::timecards::JOB_KIND)?;
        let key = history
            .iter()
            .filter(|row| {
                if row.kind.as_str() != paycom::timecards::JOB_KIND {
                    return false;
                }
                serde_json::from_str::<Value>(&row.request)
                    .ok()
                    .and_then(|value| PeriodSync::parse(&value).ok().flatten())
                    .is_some_and(|request| request.period() == *period)
            })
            .max_by(|a, b| (&a.created_at, &a.id).cmp(&(&b.created_at, &b.id)))
            .and_then(|row| {
                row.idempotency_key
                    .strip_prefix("employees:")?
                    .strip_suffix(":paycom")
                    .map(str::to_owned)
            });
        // jobs_keyed already sorted these rows by Paycom first, then by key.
        let mut rows = key
            .as_deref()
            .map(|key| batch_rows(history, &prefix(key)))
            .unwrap_or_default();
        // Release the rest of the history's capacity before parsing the day requests.
        rows.shrink_to_fit();
        (key, rows)
    };
    status(store, id, period, Batch::Read(key.as_deref()), rows)
}

pub(crate) fn enqueue_employee_sync(
    store: &Store,
    id: &str,
    actor: Asker<'_>,
    key: &str,
    period: &EmployeeTimecardPeriod,
) -> Result<EmployeeSyncStatus> {
    period.start()?;
    // Return an accepted immutable batch before checking today's date or connections.
    let existing = batch_jobs(store, id, key)?;
    if !existing.is_empty() {
        return status(store, id, period, Batch::Enqueue(key), existing);
    }
    store.timecard_period(id, None, None, Some(period))?;
    let paycom_request = PeriodSync {
        all_employees: true,
        from: period.from.clone(),
        to: period.to.clone(),
    };
    paycom_request.date(&store.find_dsp(id)?.timezone)?;
    require_connections(store, id)?;
    let through = period.to.clone().min(store.local_date(id)?);
    let templates = period_scopes(store, id, period)?;
    let start = period.start()?;
    let prefix = prefix(key);
    let mut requests = vec![(
        format!("{prefix}paycom"),
        paycom::PROVIDER,
        serde_json::to_value(paycom_request)?,
    )];
    for offset in 0..PERIOD_DAYS {
        let date = (start + offset.days()).to_string();
        if date > through {
            break;
        }
        let scope_requests = if templates.is_empty() {
            let discovery = required_discovery(store, id, &date)?;
            vec![CollectionRequest::Discover(discovery)]
        } else {
            templates
                .iter()
                .map(|template| {
                    let mut scope = template.clone();
                    scope.date = date.clone();
                    CollectionRequest::Scoped(scope)
                })
                .collect()
        };
        let request = DayRequest {
            date: date.clone(),
            scope_requests,
        };
        request.validate()?;
        requests.push((
            format!("{prefix}cortex:{date}"),
            cortex::PROVIDER,
            serde_json::to_value(request)?,
        ));
    }
    store.enqueue_batch(id, Some(actor), &requests)?;
    let rows = batch_jobs(store, id, key)?;
    status(store, id, period, Batch::Enqueue(key), rows)
}
