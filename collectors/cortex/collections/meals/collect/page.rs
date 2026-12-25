//! A day's meals read with a page: Cortex's application asked for each route in tabs, its
//! responses read by the hook, and a route the hook can't read from its rendered page.
use super::*;
use crate::collections::routes::page::MOVE;
use dispatch_core::{
    collection::browser::{
        browseros,
        page::{Page, call},
    },
    db::s,
};
use std::{
    sync::{
        LazyLock,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::time::{Instant, sleep};

mod routes;

use routes::*;

// The route's content has not settled yet; read it again.
const CONTENT_NOT_READY: &[dispatch_core::Code] = &[
    codes::CORTEX_CONTENT_INCOMPLETE,
    dispatch_core::Code::BrowserNavigationPending,
    dispatch_core::Code::BrowserScriptFailed,
    codes::CORTEX_SCOPE_MISMATCH,
    dispatch_core::Code::VerificationRequired,
];
/// How long the application may take to answer a move before the route's page is loaded.
const MOVE_DEADLINE: Duration = Duration::from_secs(20);
/// `meal_ask.js`, which asks the application's own API action for one itinerary.
const ASK: &str = include_str!("../../../scripts/meal_ask.js");
/// A page script without the trailing `;` its formatter adds, so it can be called.
fn script(source: &str) -> &str {
    source.trim().trim_end_matches(';')
}
const RULES: &str = include_str!("../../../scripts/meal_rules.js");
/// `meal.js`, given the rules it shares with the hook.
static EXTRACT: LazyLock<String> = LazyLock::new(|| {
    format!(
        "(input)=>({})(input,{})",
        script(include_str!("../../../scripts/meal.js")),
        script(RULES)
    )
});
/// `meal_hook.js`, installed with the rules it shares with `meal.js`.
pub(super) static HOOK: LazyLock<String> = LazyLock::new(|| {
    format!(
        "({})({})",
        script(include_str!("../../../scripts/meal_hook.js")),
        script(RULES)
    )
});
/// What a read of the page asks `meal.js` for.
#[derive(Clone, Copy)]
enum Ask<'a> {
    /// Only that the page shows the scope's station, day and provider, read once.
    Scope,
    /// A route's evidence, once three reads agree.
    Detail(&'a Candidate),
}
impl Ask<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Scope => "scope",
            Self::Detail(_) => "detail",
        }
    }
    fn candidate(&self) -> Option<&Candidate> {
        match self {
            Self::Scope => None,
            Self::Detail(candidate) => Some(candidate),
        }
    }
}
impl Driver {
    async fn meal_read(
        &self,
        page: &Page,
        scope: &Scope,
        ask: Ask<'_>,
        metrics: &Recorder,
    ) -> Result<Value> {
        // Main-world access is needed for the observed React props. Bound both
        // the CDP target and the in-page URL before inspecting application data.
        let frame = page.frame().await?;
        let url = url::Url::parse(s(&frame, "url"))
            .map_err(|_| Error::new("cortex_content_incomplete", 502))?;
        ensure(
            url.origin().ascii_serialization() == self.origin,
            "verification_required",
            409,
        )?;
        let input = json!({"kind":ask.kind(),"scope":scope,"candidate":ask.candidate(),"origin":self.origin});
        let result = self
            .browser()?
            .evaluate(&page.id, &call(&EXTRACT, &input))
            .await?;
        evidence(result, metrics)
    }
    /// Loads the page `ask` reads and reads it once its document is the new one: a route
    /// once three reads running agree, the scope at the first read that shows it.
    async fn meal_page(
        &self,
        page: &Page,
        scope: &Scope,
        ask: Ask<'_>,
        metrics: &Recorder,
    ) -> Result<Value> {
        let url = self.meal_url(scope, ask.candidate());
        let mut previous = page.start_navigation(&url).await?;
        let mut loaded = false;
        let agree = if matches!(ask, Ask::Scope) { 0 } else { 2 };
        let deadline = Instant::now() + Duration::from_secs(30);
        // Cortex occasionally settles on another route's details and never
        // corrects itself. One reload recovers it without hiding a real mismatch.
        let mut reload = Some(Instant::now() + Duration::from_secs(10));
        let mut last = None;
        let mut stable = 0;
        let mut last_error = "cortex_content_incomplete".to_owned();
        while Instant::now() < deadline {
            // The page it leaves would answer for the one it loads.
            loaded = loaded || !page.navigation(&previous).await?.is_null();
            if !loaded {
                sleep(Duration::from_millis(50)).await;
                continue;
            }
            match self.meal_read(page, scope, ask, metrics).await {
                Ok(value) => {
                    let mut evidence = value.clone();
                    if let Some(itinerary) = evidence["itinerary"].as_object_mut() {
                        itinerary.remove("observedAt");
                    }
                    if last.as_ref() == Some(&evidence) {
                        stable += 1;
                    } else {
                        stable = 0;
                    }
                    last = Some(evidence);
                    if stable >= agree {
                        return Ok(value);
                    }
                }
                Err(error) if error.is_any(CONTENT_NOT_READY) => {
                    last = None;
                    stable = 0;
                    if error.is(codes::CORTEX_SCOPE_MISMATCH)
                        && reload.is_some_and(|at| Instant::now() >= at)
                    {
                        reload = None;
                        previous = page.start_navigation(&url).await?;
                        loaded = false;
                    }
                    last_error = error.code;
                }
                Err(error) => return Err(error),
            }
            sleep(Duration::from_millis(if agree > 0 { 300 } else { 50 })).await;
        }
        Err(Error::new(&last_error, 502))
    }
    /// One route's evidence as the hook reads it, or from its rendered page when the hook
    /// can't. `moving` is whether the tab shows Cortex's application, which can move to the
    /// route, and is kept up to date.
    async fn read_route(
        &self,
        page: &Page,
        scope: &Scope,
        candidate: &Candidate,
        moving: &mut bool,
        metrics: &Recorder,
    ) -> Result<Value> {
        let url = self.meal_url(scope, Some(candidate));
        let expect = format!(
            "!!window.__dispatchMeals && window.__dispatchMeals.expect({})",
            json!({"candidate": candidate, "scope": scope, "origin": self.origin})
        );
        if *moving {
            let told = self.browser()?.evaluate(&page.id, &expect).await;
            let moved = told.is_ok_and(|v| v == true)
                && page
                    .evaluate(&call(MOVE, &json!(url)))
                    .await
                    .is_ok_and(|v| v == true);
            if moved && let Some(result) = self.hook_result(page, scope, candidate, metrics).await?
            {
                return evidence(result, metrics);
            }
            // The application did not answer, or its request failed: load the page.
            metrics.detail("meal_move_reloaded");
        }
        // A loaded page is told its route once its own document has the hook: the page
        // it leaves has one too, and must not be the one told.
        let previous = page.start_navigation(&url).await?;
        let deadline = Instant::now() + Duration::from_secs(30);
        while page.navigation(&previous).await?.is_null() {
            ensure(Instant::now() < deadline, "cortex_content_incomplete", 502)?;
            sleep(Duration::from_millis(50)).await;
        }
        while !self
            .browser()?
            .evaluate(&page.id, &expect)
            .await
            .is_ok_and(|v| v == true)
        {
            if Instant::now() >= deadline {
                // meal.js's check: a tab sent elsewhere was sent to sign in.
                let frame = page.frame().await?;
                let cortex = url::Url::parse(s(&frame, "url"))
                    .is_ok_and(|u| u.origin().ascii_serialization() == self.origin);
                return Err(if cortex {
                    Error::new("cortex_content_incomplete", 502)
                } else {
                    Error::new("verification_required", 409)
                });
            }
            sleep(Duration::from_millis(50)).await;
        }
        *moving = true;
        match self.hook_result(page, scope, candidate, metrics).await? {
            Some(result) => evidence(result, metrics),
            None => self.rendered(scope, candidate, metrics).await,
        }
    }
    /// What the hook read for `candidate`, or none when the application's request for it
    /// failed or no request came within 20 s. A request Cortex throttled ends the collection
    /// (`cortex_throttled`), as no other way of reading the route asks Cortex for less.
    async fn hook_result(
        &self,
        page: &Page,
        scope: &Scope,
        candidate: &Candidate,
        metrics: &Recorder,
    ) -> Result<Option<Value>> {
        let deadline = Instant::now() + MOVE_DEADLINE;
        let take = format!(
            "window.__dispatchMeals && window.__dispatchMeals.take({})",
            json!(candidate.id)
        );
        while Instant::now() < deadline {
            match self.browser()?.evaluate(&page.id, &take).await {
                // A route's own page throttled: the account cools, and the collection's next
                // attempt reads it.
                Ok(value) if value["throttled"] == true => {
                    metrics.detail("meal_throttled");
                    gate::of(&self.origin, scope.provider.as_str()).throttled(gate::PAUSE);
                    return Err(Error::new(codes::CORTEX_THROTTLED.as_str(), 502));
                }
                Ok(value) if value["unanswered"] == true => {
                    metrics.detail("meal_hook_unanswered");
                    return Ok(None);
                }
                Ok(value) if value.is_object() => return Ok(Some(value)),
                Ok(_) => (),
                Err(error) if error.is_any(CONTENT_NOT_READY) => (),
                Err(error) => return Err(error),
            }
            sleep(Duration::from_millis(50)).await;
        }
        Ok(None)
    }
    /// A route the hook could not read, read from its rendered page by `meal.js`, in a
    /// window of its own without the hook: Cortex doesn't render a hidden tab.
    async fn rendered(
        &self,
        scope: &Scope,
        candidate: &Candidate,
        metrics: &Recorder,
    ) -> Result<Value> {
        metrics.detail("meal_hook_missed");
        let mut page = Page::open_window(self.browser()?.clone(), self.origin.clone()).await?;
        page.allow_origins(&self.origins.iter().map(String::as_str).collect::<Vec<_>>());
        let result = self
            .meal_page(&page, scope, Ask::Detail(candidate), metrics)
            .await;
        let _ = page.close().await;
        result
    }
    /// The day's routes as the list shows them, read from the list the application
    /// fetched, once the page shows the scope.
    async fn candidates(&self, scope: &Scope, metrics: &Recorder) -> Result<Vec<Candidate>> {
        self.meal_page(self.page()?, scope, Ask::Scope, metrics)
            .await?;
        let value = self.hooked_list(scope, metrics).await?;
        let rows: Vec<Candidate> = serde_json::from_value(value["candidates"].clone())
            .map_err(|_| Error::new("cortex_content_incomplete", 502))?;
        ensure(rows.len() <= 1000, "cortex_source_too_large", 502)?;
        Ok(rows)
    }
    /// The routes of the list the hook kept, once the application has it: a page that
    /// shows the scope has already received it.
    async fn hooked_list(&self, scope: &Scope, metrics: &Recorder) -> Result<Value> {
        let list = format!(
            "window.__dispatchMeals ? window.__dispatchMeals.list({}) : null",
            json!({"scope": scope, "origin": self.origin})
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match self.browser()?.evaluate(&self.page()?.id, &list).await {
                Ok(value) if value.is_object() => return evidence(value, metrics),
                Ok(_) => (),
                Err(error) if error.is_any(CONTENT_NOT_READY) => (),
                Err(error) => return Err(error),
            }
            ensure(Instant::now() < deadline, "cortex_content_incomplete", 502)?;
            sleep(Duration::from_millis(50)).await;
        }
    }
    pub(super) async fn read_day<F, Fut>(
        &self,
        scope: &Scope,
        kept: &[Itinerary],
        context: &Context<'_>,
        progress: &F,
        method: &MealMethod,
    ) -> Result<Value>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let mut records = Records::new(scope, kept);
        let candidates = self.candidates(scope, context.metrics).await?;
        records.list(&candidates)?;
        if let Some(live) = context.live {
            live.start_cortex(scope, drivers(&candidates)).await?;
        }
        // Tabs beside the first, opened once and kept for every pass.
        let mut others = Vec::new();
        for _ in 1..method.tabs.min(candidates.len()) {
            let mut page = Page::open(self.browser()?.clone(), self.origin.clone()).await?;
            page.allow_origins(&self.origins.iter().map(String::as_str).collect::<Vec<_>>());
            page.command(
                "Page.addScriptToEvaluateOnNewDocument",
                json!({"source": *HOOK}),
            )
            .await?;
            others.push(page);
        }
        let result = self
            .passes(records, context, progress, candidates, &others, method)
            .await;
        // Close the extra tabs, so they hold no memory while the capture is published.
        for page in &others {
            let _ = page.close().await;
        }
        result
    }
    /// Reads until one pass finds every listed route's record at its latest revision.
    async fn passes<F, Fut>(
        &self,
        mut records: Records<'_>,
        context: &Context<'_>,
        progress: &F,
        mut candidates: Vec<Candidate>,
        others: &[Page],
        method: &MealMethod,
    ) -> Result<Value>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let Context { metrics, live, .. } = *context;
        let scope = records.scope;
        let reads = AtomicUsize::new(0);
        let throttled = AtomicBool::new(false);
        // Later passes only re-read routes whose meals changed, so they are short.
        // Swipes arrive every few minutes at midday; allow for several of them.
        for pass in 0..6 {
            // Routes the list alone answers: one without meals or whose punches can't be
            // read, and a finished one Timecard holds unchanged.
            for c in &candidates {
                if records.current(c) {
                    continue;
                }
                let Some(route) = self.answered_by_list(&records, c, metrics) else {
                    continue;
                };
                if let Some(live) = live {
                    live.route(scope, records.started_at, &route).await?;
                }
                records.add(c, Some(route));
            }
            let lanes = {
                let routes = Routes {
                    driver: self,
                    browser: self.browser()?,
                    scope,
                    pending: candidates.iter().filter(|c| !records.current(c)).collect(),
                    next: AtomicUsize::new(0),
                    stopped: AtomicBool::new(false),
                    throttled: &throttled,
                    reads: &reads,
                    done: AtomicUsize::new(records.len()),
                    total: candidates.len(),
                    metrics,
                    live,
                    started_at: records.started_at,
                    progress,
                    method,
                };
                // Drain every tab even when one fails. Dropping a sibling's in-flight
                // command closes the shared browser transport.
                // The first tab shows the list's application; the others show whatever
                // their last read left, which a first read in each loads.
                futures_util::future::join_all(
                    std::iter::once((self.page()?, true))
                        .chain(others.iter().map(|page| (page, pass > 0)))
                        .map(|(page, loaded)| routes.lane(page, loaded)),
                )
                .await
            };
            for lane in lanes {
                for (c, read) in lane? {
                    records.add(c, read);
                }
            }
            // A finished day changes no more: when every route was complete and read
            // as listed, its list is not read again to confirm it.
            if !records.settled(&candidates) {
                progress(85, format!("Checking source changes (pass {})", pass + 1)).await?;
                // A loaded list, not a move: Cortex's application keeps the list it has.
                let next = self.candidates(scope, metrics).await?;
                records.list(&next)?;
                if !records.whole(&next) {
                    if let Some(live) = live {
                        live.cortex_drivers(drivers(&next)).await?;
                    }
                    candidates = next;
                    continue;
                }
            }
            let capture = records.capture()?;
            // A day read whole that met no throttle counts toward widening the account's
            // gate again, as a native read of a day does.
            if !throttled.load(Ordering::SeqCst) {
                gate::of(&self.origin, &scope.provider).read_clean();
            }
            progress(95, "Validating meal publication".into()).await?;
            return Ok(serde_json::to_value(capture)?);
        }
        Err(Error::new("cortex_source_changed", 502))
    }
}

/// A page script's answer: its evidence, or its failure as the code the collection knows.
fn evidence(result: Value, metrics: &Recorder) -> Result<Value> {
    if let Some(error) = result["error"].as_str() {
        metrics.detail(s(&result, "reason"));
        let allowed = [
            codes::CORTEX_SCOPE_MISMATCH,
            codes::CORTEX_CONTENT_INCOMPLETE,
            codes::CORTEX_TIMEZONE_MISMATCH,
            codes::CORTEX_SOURCE_TOO_LARGE,
            codes::CORTEX_INVALID_MEAL_EVIDENCE,
            codes::CORTEX_INVALID_IDENTITY,
            codes::CORTEX_SOURCE_CHANGED,
            codes::INVALID_CORTEX_SCOPE,
            dispatch_core::Code::CaptchaRequired,
        ];
        return Err(Error::new(
            if dispatch_core::Code::text_is_any(error, &allowed) {
                error
            } else {
                "cortex_content_incomplete"
            },
            502,
        ));
    }
    Ok(result)
}

#[cfg(test)]
#[path = "../../../tests/backend/collections/meals/page.rs"]
mod tests;
