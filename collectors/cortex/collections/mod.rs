//! What Cortex reads, one module per kind of data, each kept by one feature.
pub mod associates;
pub mod daily_performance;
pub mod dvic;
pub mod meals;
pub mod routes;
pub mod shifts;
pub mod vans;
pub(crate) mod verification;
pub mod weekly_scorecard;

use crate::{
    connection::Driver,
    discovery::{CollectionRequest, Scope},
};
use dispatch_core::{
    Result,
    collection::browser::{Collected, Pending, Run},
};
use serde::Serialize;
use serde_json::Value;

/// One of Cortex's collections, as a job runs it.
pub(crate) struct Entry {
    pub job_kind: &'static str,
    /// The job's message while it collects.
    pub progress: &'static str,
    /// Whether a request is for this collection.
    is: fn(&Value) -> bool,
    /// What a request brings in fixture mode.
    pub fixture: fn(&Value) -> Result<Collected>,
    pub collect: for<'a> fn(&'a mut Driver, &'a Run<'a>) -> Pending<'a, Collected>,
}
/// Every collection. Meal breaks come last: their requests carry no tag, and any that names
/// no other collection is read as theirs.
static ENTRIES: [Entry; 8] = [
    Entry {
        job_kind: weekly_scorecard::JOB_KIND,
        progress: "Collecting weekly scorecard",
        is: weekly_scorecard::Request::is,
        fixture: |request| {
            let request = weekly_scorecard::Request::read(request)?;
            let scope = fixture_scope(&request.scope_request())?;
            collected(&weekly_scorecard::fixture(&request)?, Some(&scope))
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = weekly_scorecard::Request::read(run.request)?;
                let (capture, scope) = driver.collect_weekly_scorecard(&request, run).await?;
                collected(&capture, Some(&scope))
            })
        },
    },
    Entry {
        job_kind: daily_performance::JOB_KIND,
        progress: "Collecting daily performance",
        is: daily_performance::Request::is,
        fixture: |request| {
            let request = daily_performance::Request::read(request)?;
            let scope = fixture_scope(&request.scope_request())?;
            collected(&daily_performance::fixture(&request)?, Some(&scope))
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = daily_performance::Request::read(run.request)?;
                let (capture, scope) = driver.collect_daily_performance(&request, run).await?;
                collected(&capture, Some(&scope))
            })
        },
    },
    Entry {
        job_kind: routes::JOB_KIND,
        progress: "Collecting routes",
        is: routes::Request::is,
        fixture: |request| {
            let request = routes::Request::read(request)?;
            collected_routes(routes::fixture(&request)?)
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = routes::Request::read(run.request)?;
                collected_routes(driver.collect_routes(&request, run).await?)
            })
        },
    },
    Entry {
        job_kind: dvic::JOB_KIND,
        progress: "Collecting DVIC",
        is: dvic::Request::is,
        fixture: |request| {
            let request = dvic::Request::read(request)?;
            let scope = fixture_scope(&request.scope_request())?;
            collected(&dvic::fixture(&request)?, Some(&scope))
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = dvic::Request::read(run.request)?;
                let (capture, scope) = driver.collect_dvic(&request, run).await?;
                collected(&capture, Some(&scope))
            })
        },
    },
    Entry {
        job_kind: associates::JOB_KIND,
        progress: "Collecting the roster",
        is: associates::Request::is,
        fixture: |request| {
            let request = associates::Request::read(request)?;
            collected(&associates::fixture(&request)?, None)
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = associates::Request::read(run.request)?;
                collected(&driver.collect_associates(&request, run).await?, None)
            })
        },
    },
    Entry {
        job_kind: vans::JOB_KIND,
        progress: "Collecting vans",
        is: vans::Request::is,
        fixture: |request| {
            let request = vans::Request::read(request)?;
            collected(&vans::fixture(&request)?, None)
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = vans::Request::read(run.request)?;
                collected(&driver.collect_vans(&request, run).await?, None)
            })
        },
    },
    Entry {
        job_kind: shifts::JOB_KIND,
        progress: "Collecting schedules",
        is: shifts::Request::is,
        fixture: |request| {
            let request = shifts::Request::read(request)?;
            collected(&shifts::fixture(&request)?, None)
        },
        collect: |driver, run| {
            Box::pin(async move {
                let request = shifts::Request::read(run.request)?;
                collected(&driver.collect_shifts(&request, run).await?, None)
            })
        },
    },
    Entry {
        job_kind: meals::JOB_KIND,
        progress: "Collecting meal breaks",
        is: |_| true,
        fixture: meals::collect_fixture,
        collect: meals::collect,
    },
];
/// The collection `request` is for.
pub(crate) fn entry_for(request: &Value) -> &'static Entry {
    ENTRIES
        .iter()
        .find(|entry| (entry.is)(request))
        .expect("meal breaks take any request")
}
/// The scope fixture mode finds for a station's reports.
fn fixture_scope(request: &CollectionRequest) -> Result<Scope> {
    request.scope("area-fixture", "company-fixture")
}
/// A finished collection of `data`, with the scope it was read in if its keeper needs one.
fn collected(data: &impl Serialize, scope: Option<&Scope>) -> Result<Collected> {
    Ok(Collected {
        data: serde_json::to_value(data)?,
        scope: scope.map(serde_json::to_value).transpose()?,
    })
}
/// A day of routes, its responses carried compressed (`routes::Capture::carried`).
fn collected_routes(capture: routes::Capture) -> Result<Collected> {
    let scope = serde_json::to_value(&capture.scope)?;
    Ok(Collected {
        data: capture.carried()?,
        scope: Some(scope),
    })
}

/// Extra synthetic people for a large local schedule preview. Keep the same transporter
/// IDs across both fixture collections, including when Run now reads shifts again.
fn extra_drivers() -> Vec<(String, String)> {
    std::env::var("DISPATCH_FIXTURE_EXTRA_DRIVERS")
        .unwrap_or_default()
        .lines()
        .take(80)
        .enumerate()
        .map(|(i, name)| (format!("preview-{i}"), name.to_owned()))
        .collect()
}

#[cfg(test)]
#[path = "../tests/backend/collections/requests.rs"]
mod tests;
