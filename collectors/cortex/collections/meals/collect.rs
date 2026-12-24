use super::{
    capture::{Capture, Coverage, Itinerary},
    day::{DayCapture, DayRequest},
    live::Writer,
};
use crate::{
    codes,
    connection::{
        Driver,
        gate::{self, Authority},
        kept,
    },
    discovery::Scope,
};
use dispatch_core::{
    Error, Result,
    collection::{browser::Run, metrics::Recorder},
    db::now,
    ensure,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashSet, future::Future};

mod native;
mod page;
mod records;
mod rules;

use page::HOOK;
use records::Records;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Candidate {
    id: String,
    transporter_id: String,
    driver: String,
    route: String,
    route_complete: bool,
    meals: Vec<Punch>,
    /// The rule the route's punches broke, when they can't be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    unreadable: Option<String>,
    revision: String,
}
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Punch {
    id: String,
    start: i64,
    end: Option<i64>,
}
/// How a day's meals are read: first with no page, else in tabs that ask the application's
/// API action for each route, or move the application to it, without rendering. Compare the
/// alternatives with the `measure_meal_method` operator probe.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub(crate) struct MealMethod {
    /// Tabs reading routes at once.
    pub tabs: usize,
    /// Routes each tab waits for at once. Cortex's application fetches each route it is
    /// asked for or moved to, even while an earlier one is still loading, and the hook reads
    /// every response for its own route, so the tab waits on Cortex for all of them together.
    pub in_flight: usize,
    /// The day is read first with no page, with the browser's session: its list and the
    /// itineraries of the routes it needs, signed and downloaded as the routes collection's
    /// are, and read by the meal rules here. A day that can't be read so, or every day
    /// without this, is read in the tabs.
    pub native: bool,
}
impl Default for MealMethod {
    fn default() -> Self {
        Self {
            tabs: 1,
            in_flight: 16,
            native: true,
        }
    }
}
/// What a collection is told as it reads and where it tells of it: the job's metrics, the
/// live view of what it finds, and the job's authority, asked again after a wait with no page.
#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    pub metrics: &'a Recorder,
    pub live: Option<&'a Writer>,
    pub check: &'a Authority,
}
/// Whether the scope's day has ended where its station is.
fn day_over(scope: &Scope) -> bool {
    dispatch_core::foundation::clock::zone(&scope.timezone)
        .is_ok_and(|tz| scope.date < dispatch_core::foundation::clock::today(&tz).to_string())
}
/// What `kept` holds of `c`'s route when the route was finished then and the list still
/// shows it finished, with the same driver and meals: a record nothing can change any more.
fn finished<'a>(kept: &'a [Itinerary], c: &Candidate) -> Option<&'a Itinerary> {
    let route = kept.iter().find(|k| k.id == c.id)?;
    let mut was: Vec<_> = route
        .meals
        .iter()
        .map(|m| (m.id.as_str(), m.start, m.end))
        .collect();
    let mut is: Vec<_> = c
        .meals
        .iter()
        .map(|m| (m.id.as_str(), m.start, m.end))
        .collect();
    was.sort();
    is.sort();
    (route.route_complete
        && c.route_complete
        && route.delivery_coverage == Coverage::Complete
        && route.transporter_id == c.transporter_id
        && route.driver == c.driver
        && route.route == c.route
        && was == is)
        .then_some(route)
}
/// A route the list shows without meals, or whose punches it can't read: there are no
/// deliveries to bound, so its itinerary is not read and its deliveries are not counted.
fn without_meals(c: &Candidate, at: i64) -> Itinerary {
    Itinerary {
        id: c.id.clone(),
        transporter_id: c.transporter_id.clone(),
        driver: c.driver.clone(),
        route: c.route.clone(),
        observed_at: at,
        route_complete: c.route_complete,
        delivery_coverage: Coverage::Unavailable,
        meals: Vec::new(),
        source_url: None,
        unreadable: c.unreadable.clone(),
    }
}
/// A day's meals read from responses already kept, as live route data keeps a day's: its
/// list as `list`, and each itinerary `itinerary` gives by its id, read by the meal rules as
/// a collection's are, each route as of `at`, when the responses were read. None when the day's
/// meals can't be read from them whole: a route's itinerary is missing, a response is not the
/// route the list names, or a meal changed between the list and it. `kept` is what Timecard
/// already holds for the scope: a finished route it holds unchanged needs no itinerary. Each
/// response is asked for as it is needed and read away from the threads serving requests.
async fn from_responses<F, Fut>(
    scope: &Scope,
    list: String,
    kept: &[Itinerary],
    at: i64,
    itinerary: F,
) -> Result<Option<Capture>>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = Result<Option<String>>>,
{
    let of = scope.clone();
    let listed = tokio::task::spawn_blocking(move || {
        let summaries = serde_json::from_str::<Value>(&list).ok()?;
        rules::candidates(&summaries, &of).ok()
    })
    .await;
    let Ok(Some(candidates)) = listed else {
        return Ok(None);
    };
    let mut itineraries = Vec::with_capacity(candidates.len());
    for c in candidates {
        let route = if c.meals.is_empty() {
            without_meals(&c, at)
        } else if let Some(route) = finished(kept, &c) {
            route.clone()
        } else {
            let Some(text) = itinerary(c.id.clone()).await? else {
                return Ok(None);
            };
            let of = scope.clone();
            let read = tokio::task::spawn_blocking(move || rules::detail(&text, &c, &of)).await;
            let Ok(Ok(route)) = read else {
                return Ok(None);
            };
            route
        };
        itineraries.push(Itinerary {
            observed_at: at,
            source_url: None,
            ..route
        });
    }
    Ok(Some(Capture {
        scope: scope.clone(),
        started_at: at,
        finished_at: at,
        itineraries,
    }))
}
/// The scope's day of meals read from the live route data the DSP holds of today, with no
/// request to Cortex: none when its keeper has no such read to give, or one the day's meals
/// can't be read from whole, and the day is collected. The keeper gives the read's list, then
/// each itinerary needed, a turn each, and the meal rules read them here; a read replaced
/// meanwhile gives no more, and is no day. Each route names the Cortex page it would be read
/// from, and the day is checked as a collected one is.
async fn live_meals(run: &Run<'_>, scope: &Scope, origin: &str) -> Option<Value> {
    let live = kept(run, json!({"live": scope})).await.ok()?;
    let (at, list) = (live["at"].as_i64()?, live["list"].as_str()?.to_owned());
    let held = kept_meals(run, scope).await.unwrap_or_default();
    let itinerary = |id: String| async move {
        let question = json!({"liveItinerary": {"scope": scope, "at": at, "id": id}});
        let answer = kept(run, question).await?;
        Ok(answer.as_str().map(str::to_owned))
    };
    let mut day = from_responses(scope, list, &held, at, itinerary)
        .await
        .ok()??;
    // The read every response came from is the one the keeper still holds.
    let still = kept(run, json!({"live": scope})).await.ok()?;
    if still["at"].as_i64() != Some(at) {
        return None;
    }
    for route in &mut day.itineraries {
        route.source_url = Some(format!("{origin}{}", scope.detail_path(&route.id)));
    }
    day.validate(scope).ok()?;
    serde_json::to_value(day).ok()
}
/// The routes Timecard already holds for `scope`, which the collection need not read again
/// while they stay as they were.
async fn kept_meals(run: &Run<'_>, scope: &Scope) -> Result<Vec<Itinerary>> {
    let kept = kept(run, serde_json::to_value(scope)?).await?;
    if kept.is_null() {
        return Ok(Vec::new());
    }
    Ok(serde_json::from_value(kept)?)
}
impl Driver {
    fn meal_url(&self, scope: &Scope, candidate: Option<&Candidate>) -> String {
        let path = candidate
            .map(|c| scope.detail_path(&c.id))
            .unwrap_or_else(|| scope.list_path());
        format!("{}{path}", self.origin)
    }
    /// Every scope the day's request names, one after another.
    pub(super) async fn collect_meals_of_day(
        &mut self,
        request: &DayRequest,
        run: &Run<'_>,
    ) -> Result<DayCapture> {
        let count = request.scope_requests.len();
        let mut captures = Vec::with_capacity(count);
        for (index, scope_request) in request.scope_requests.iter().enumerate() {
            // Every scope begins with a lease/connection/permission check.
            run.progress(
                10 + (index * 85 / count) as i64,
                format!("{} · scope {} of {}", request.date, index + 1, count),
            )
            .await?;
            let scope = self.resolve_scope(scope_request, run.metrics).await?;
            let data = self
                .day_of_meals(run, &scope, |progress, message| {
                    run.progress(
                        10 + (index as i64 * 100 + progress) * 85 / (count as i64 * 100),
                        format!("{} · {} · {message}", request.date, scope.station),
                    )
                })
                .await?;
            captures.push(serde_json::from_value(data)?);
        }
        let day = DayCapture {
            date: request.date.clone(),
            captures,
        };
        day.validate(request)?;
        run.progress(95, "Publishing meal breaks".into()).await?;
        Ok(day)
    }
    /// A scope's day of meals: read from the live route data the DSP holds of it when its
    /// keeper can (`live_meals`), and collected from Cortex otherwise, reading again only what
    /// Timecard does not already hold.
    pub(super) async fn day_of_meals<F, Fut>(
        &mut self,
        run: &Run<'_>,
        scope: &Scope,
        progress: F,
    ) -> Result<Value>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        if let Some(day) = live_meals(run, scope, &self.origin).await {
            run.metrics.method("meals_live_route_data");
            // The job is still this worker's to publish it, as a collected day's last step asks.
            progress(95, "Validating meal publication".into()).await?;
            return Ok(day);
        }
        // What Timecard holds only saves reads: without it, every route is read.
        let kept = kept_meals(run, scope).await.unwrap_or_else(|_| {
            run.metrics.detail("meal_kept_unavailable");
            Vec::new()
        });
        Driver::collect(
            self,
            scope,
            &kept,
            &Context {
                metrics: run.metrics,
                live: Some(&Writer::new(run.state.clone(), run.job, run.owner)),
                check: &*gate::job(run),
            },
            progress,
            &MealMethod::default(),
        )
        .await
    }
    /// Every route of the scope's day, read as `method` says until one pass finds each
    /// route's record at its latest revision. `kept` is what Timecard already holds for
    /// the scope: a finished route it holds unchanged is not read again.
    pub async fn collect<F, Fut>(
        &mut self,
        scope: &Scope,
        kept: &[Itinerary],
        context: &Context<'_>,
        progress: F,
        method: &MealMethod,
    ) -> Result<Value>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let metrics = context.metrics;
        scope.validate()?;
        ensure((1..=4).contains(&method.tabs), "invalid_cortex_scope", 400)?;
        ensure(
            (1..=16).contains(&method.in_flight),
            "invalid_cortex_scope",
            400,
        )?;
        if method.native {
            match self.natively(scope, kept, context, &progress).await? {
                Ok(day) => {
                    metrics.method("meals_native");
                    return Ok(day);
                }
                Err(why) => metrics.fallback(why),
            }
        }
        self.ensure_page().await?;
        let installed = self
            .page()?
            .command(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source": *HOOK}),
            )
            .await?;
        let result = self.read_day(scope, kept, context, &progress, method).await;
        // The session's tab goes on to other collections, whose pages keep what they fetch.
        let _ = self
            .page()?
            .command(
                "Page.removeScriptToEvaluateOnNewDocument",
                json!({"identifier": installed["identifier"]}),
            )
            .await;
        result
    }
    /// A route the list alone answers: one without meals or whose punches can't be read, and
    /// a finished one Timecard holds unchanged.
    fn answered_by_list(
        &self,
        records: &Records<'_>,
        c: &Candidate,
        metrics: &Recorder,
    ) -> Option<Itinerary> {
        let route = if c.meals.is_empty() {
            metrics.detail(if c.unreadable.is_some() {
                "meal_unreadable"
            } else {
                "meal_list_only"
            });
            without_meals(c, now())
        } else {
            let route = records.finished(c)?;
            metrics.detail("meal_kept");
            route.clone()
        };
        Some(Itinerary {
            observed_at: now(),
            source_url: Some(self.meal_url(records.scope, Some(c))),
            ..route
        })
    }
}

/// The drivers a list names, as the live view shows them.
fn drivers(candidates: &[Candidate]) -> Value {
    json!(
        candidates
            .iter()
            .map(|c| json!({"id":c.transporter_id,"name":c.driver}))
            .collect::<Vec<_>>()
    )
}
