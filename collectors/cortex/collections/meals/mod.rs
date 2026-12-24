//! Meal breaks: the meal evidence of a station's day, itinerary by itinerary, shown live
//! as a collection finds it.
mod capture;
pub(crate) mod collect;
mod day;
mod live;

use super::collected;
use crate::{connection::Driver, discovery::CollectionRequest};
use dispatch_core::{
    Result,
    collection::browser::{Collected, Pending, Run},
};
use serde_json::Value;

pub use capture::{Capture, Coverage, Itinerary, JOB_KIND, Meal, fixture};
pub use day::{DayCapture, DayRequest};
pub use live::Writer;

/// What `request` brings in fixture mode.
pub(super) fn collect_fixture(request: &Value) -> Result<Collected> {
    if let Some(request) = DayRequest::parse(request)? {
        return collected(&request.fixture()?, None);
    }
    let scope = serde_json::from_value::<CollectionRequest>(request.clone())?
        .scope("area-demo", "provider-demo")?;
    collected(&fixture(&scope), Some(&scope))
}
/// Collects what the job asks for: a day of several scopes, or of one.
pub(super) fn collect<'a>(driver: &'a mut Driver, run: &'a Run<'a>) -> Pending<'a, Collected> {
    Box::pin(async move {
        if let Some(request) = DayRequest::parse(run.request)? {
            let day = driver.collect_meals_of_day(&request, run).await?;
            return collected(&day, None);
        }
        let request = serde_json::from_value(run.request.clone())?;
        let scope = driver.resolve_scope(&request, run.metrics).await?;
        let data = driver
            .day_of_meals(run, &scope, |progress, message| {
                run.progress(progress, message)
            })
            .await?;
        Ok(Collected {
            data,
            scope: Some(serde_json::to_value(scope)?),
        })
    })
}
