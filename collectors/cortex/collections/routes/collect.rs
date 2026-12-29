//! A day's routes. The scope comes from discovery, as for meals. The day is read first
//! with no page at all (`native`): the browser's session, and every read signed here with
//! the key the list's page carries; the browser closes once that reads it whole.
//!
//! Otherwise the route list is taken as the page's own data response, which the page
//! signs, arrives: one page load. Every itinerary and the newer routes page's list are
//! then signed by that loaded application and downloaded (`signed`). Whatever that does
//! not read is read by moves inside the application: the address changes as a click in
//! the list would change it, and the application fetches just that itinerary. An
//! itinerary the application does not answer for is read by loading its own page instead.
//!
//! A job reads a day in its driver's tab; a feature reading a day's lists outside a job, in the
//! browser it opened (`Browser`), the same way.
use super::{
    Authority, Method, NATIVE, Navigation, Wanted,
    capture::{Capture, Compressed, ItineraryCapture, Lists, Request, itineraries_listed},
    native::{Failure, Native},
    page::{MOVE_FAILED, patterns},
    protocol::{CaptureBudget, ITINERARY, SUMMARIES, owned_by, parsed},
};
use crate::{
    connection::{Driver, Tab, gate},
    discovery::Scope,
};
use dispatch_core::{
    Error, Result,
    collection::{
        browser::{Run, page::Page},
        metrics::Recorder,
    },
    db::now,
    ensure,
};
use serde_json::Value;
use std::{
    future::Future,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
};

/// A read's diagnostics and the caller's authority to resume provider requests.
pub(super) struct ReadContext<'a> {
    pub metrics: &'a Recorder,
    pub check: &'a Authority,
}

/// A collection page can run its own map timers, even during a historical read.
/// The native live reader is the only source of driver locations.
pub(crate) async fn block_map(page: &Page) -> Result<()> {
    // Chromium accepts the block list on a new tab but only enforces it
    // after the Network domain has been enabled on that same tab.
    page.monitor_loading().await?;
    let path = format!("*{}*", super::protocol::LOCATIONS);
    page.command("Network.setBlockedURLs", serde_json::json!({"urls":[path]}))
        .await?;
    Ok(())
}

impl Tab<'_> {
    /// The scope of the day `request` names: the service area and provider it names, or
    /// found on Cortex as discovery finds them.
    pub(super) async fn routes_scope(
        &mut self,
        request: &Request,
        metrics: &Recorder,
    ) -> Result<Scope> {
        request.validate()?;
        self.resolve_scope(&request.scope_request(), metrics).await
    }
    /// The lists of the day in `scope`, and of its itineraries those `wanted` picks from them,
    /// read in the application's page: the list as the page loads it, the rest as the
    /// application signs it, and by moves what that misses.
    pub(super) async fn read_in_page<F, Fut>(
        &mut self,
        scope: &Scope,
        wanted: &Wanted<'_>,
        method: &Method,
        context: &ReadContext<'_>,
        progress: &F,
    ) -> Result<PageRead>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        let metrics = context.metrics;
        let started_at = now();
        self.ensure_page().await?;
        block_map(self.page).await?;
        let summaries_body = self
            .capture_page(
                self.page,
                &format!("{}{}", self.origin, scope.list_path()),
                SUMMARIES,
                false,
                metrics,
            )
            .await?;
        let bytes = CaptureBudget::default();
        bytes.add(summaries_body.len())?;
        let summaries = parsed(&summaries_body, "itinerarySummaries")?;
        let listed = wanted(&summaries)?;
        progress(15, format!("Reading {} itineraries", listed.len())).await?;
        let read = self
            .read_signed(scope, &listed, method.downloads, &bytes, context, progress)
            .await?;
        let mut itineraries = read.itineraries;
        let todo: Vec<usize> = (0..listed.len())
            .filter(|index| itineraries[*index].is_none())
            .collect();
        if !todo.is_empty() {
            metrics.detail("routes_signed_moved");
            let lanes = Lanes {
                tab: &*self,
                scope,
                listed: &listed,
                todo: &todo,
                metrics,
                progress,
                next: AtomicUsize::new(0),
                done: AtomicUsize::new(listed.len() - todo.len()),
                stopped: AtomicBool::new(false),
                bytes: &bytes,
            };
            for (index, captured) in lanes.read_all(method.tabs).await? {
                itineraries[index] = Some(captured);
            }
        }
        // Whether moves read any of the day, after the application's signatures.
        let moved = !todo.is_empty() || read.routes.is_none();
        let route_summaries = match read.routes {
            Some(value) => value,
            None => {
                let body = self.route_summaries(scope, metrics).await?;
                bytes.add(body.len())?;
                parsed(&body, "rmsRouteSummaries")?
            }
        };
        let itineraries = itineraries
            .into_iter()
            .map(|c| c.ok_or_else(|| Error::new("routes_capture_invalid", 502)))
            .collect::<Result<Vec<_>>>()?;
        // The application's signatures alone read the day, or moves as well.
        let method = if moved {
            "routes_signed_moved"
        } else {
            "routes_signed"
        };
        metrics.method(method);
        Ok(PageRead {
            lists: Lists::of(scope, started_at, summaries, route_summaries),
            itineraries,
            method,
        })
    }
}

/// What the application's page gave of a day, not yet checked.
pub(super) struct PageRead {
    pub lists: Lists,
    itineraries: Vec<ItineraryCapture>,
    /// What read it, as a job's metrics name it.
    pub method: &'static str,
}

/// The day `request` names, in `scope`, read natively by `reader` and checked as every
/// capture is; none, saying why in the job's metrics (`Failure::label`), when it must be read
/// another way.
pub(super) async fn read_natively<F, Fut>(
    mut reader: Native,
    request: &Request,
    scope: &Scope,
    context: &ReadContext<'_>,
    progress: &F,
) -> Result<Option<Capture>>
where
    F: Fn(i64, String) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    let metrics = context.metrics;
    let read = match reader.read(scope, request.mode, context.check).await {
        Ok(capture) => {
            progress(95, "Validating routes".into()).await?;
            capture
                .checked_native(request)
                .await
                .map_err(|_| Failure::Invalid)
        }
        Err(failure) => Err(failure),
    };
    match read {
        Ok(capture) => {
            metrics.method(NATIVE);
            Ok(Some(capture))
        }
        Err(Failure::Throttled(error) | Failure::Stopped(error)) => Err(error),
        Err(failure) => {
            metrics.detail(failure.label());
            metrics.fallback(failure.label());
            Ok(None)
        }
    }
}

impl Driver {
    pub(crate) async fn collect_routes(
        &mut self,
        request: &Request,
        run: &Run<'_>,
    ) -> Result<Capture> {
        self.collect_routes_with(
            request,
            &Method::default(),
            run.metrics,
            |progress, message| run.progress(progress, message),
            &{
                let (state, job, owner) =
                    (run.state.clone(), run.job.to_owned(), run.owner.to_owned());
                let request = request.clone();
                move || {
                    let (state, job, owner, request) =
                        (state.clone(), job.clone(), owner.clone(), request.clone());
                    Box::pin(async move {
                        state
                            .read(move |db| {
                                let dsp = db.guard(&job, &owner)?;
                                ensure(
                                    db.profile(&dsp.id)?.station_code == request.station
                                        && dsp.timezone == request.timezone,
                                    "routes_scope_mismatch",
                                    409,
                                )
                            })
                            .await
                    })
                }
            },
        )
        .await
    }
    /// The day `request` names, its scope found and the day read as `method` reads it: natively
    /// when it says so, and in the application's page otherwise or when that fails.
    pub(crate) async fn collect_routes_with<F, Fut>(
        &mut self,
        request: &Request,
        method: &Method,
        metrics: &Recorder,
        progress: F,
        check: &Authority,
    ) -> Result<Capture>
    where
        F: Fn(i64, String) -> Fut,
        Fut: Future<Output = Result<()>>,
    {
        ensure(
            (1..=4).contains(&method.tabs) && (1..=16).contains(&method.downloads),
            "routes_capture_invalid",
            502,
        )?;
        progress(5, "Finding the station".into()).await?;
        request.validate()?;
        let scope = self
            .resolve_scope(&request.scope_request(), metrics)
            .await?;
        let context = ReadContext { metrics, check };
        progress(10, "Reading the route list".into()).await?;
        if method.navigation == Navigation::Native {
            let reader = self.native().await?;
            if let Some(day) = read_natively(reader, request, &scope, &context, &progress).await? {
                // Nothing needs its browser after.
                self.close_browser().await;
                return Ok(day);
            }
        }
        let every = |summaries: &Value| itineraries_listed(summaries, &scope);
        // A job that read with the session a sign-in saved has no page: its day is read again in
        // the browser it then starts (`browser_required`).
        let read = self
            .tab()?
            .read_in_page(&scope, &every, method, &context, &progress)
            .await?;
        progress(95, "Validating routes".into()).await?;
        Capture::of(request.mode, read.lists, read.itineraries)
            .checked(request)
            .await
    }
}

/// The itineraries still to read, shared by the tabs.
struct Lanes<'a, F> {
    tab: &'a Tab<'a>,
    scope: &'a Scope,
    listed: &'a [(String, String)],
    /// The places in `listed` still to read.
    todo: &'a [usize],
    metrics: &'a Recorder,
    progress: &'a F,
    next: AtomicUsize,
    done: AtomicUsize,
    stopped: AtomicBool,
    bytes: &'a CaptureBudget,
}
impl<F, Fut> Lanes<'_, F>
where
    F: Fn(i64, String) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    /// Every itinerary still to read, by its place in `listed`, in at most `tabs` tabs at once.
    async fn read_all(&self, tabs: usize) -> Result<Vec<(usize, ItineraryCapture)>> {
        let tab = self.tab;
        let mut others = Vec::new();
        for _ in 1..tabs.min(self.todo.len()) {
            let mut page = Page::open(tab.browser.clone(), tab.origin.to_owned()).await?;
            page.allow_origins(&tab.origins.iter().map(String::as_str).collect::<Vec<_>>());
            block_map(&page).await?;
            others.push(page);
        }
        // Drain every tab even when one fails. Dropping a sibling's in-flight command
        // closes the shared browser transport. The first tab shows the list's
        // application already; the others load their first itinerary's page.
        let read = futures_util::future::join_all(
            std::iter::once((&*tab.page, true))
                .chain(others.iter().map(|page| (page, false)))
                .map(|(page, loaded)| self.read(page, loaded)),
        )
        .await;
        for page in &others {
            let _ = page.close().await;
        }
        Ok(gate::drained(read)?.into_iter().flatten().collect())
    }
    /// Reads itineraries in one tab until none are left. `loaded` is whether the tab
    /// already shows the application it can move within.
    async fn read(&self, page: &Page, loaded: bool) -> Result<Vec<(usize, ItineraryCapture)>> {
        let mut ready = loaded;
        if ready {
            page.command("Fetch.enable", patterns(&[ITINERARY], "Response"))
                .await?;
        }
        let result = self.lane(page, &mut ready).await;
        if ready {
            self.tab.stop_pausing(page).await;
        }
        if result.is_err() {
            self.stopped.store(true, Ordering::SeqCst);
        }
        result
    }
    async fn lane(&self, page: &Page, ready: &mut bool) -> Result<Vec<(usize, ItineraryCapture)>> {
        let tab = self.tab;
        let mut read = Vec::new();
        while !self.stopped.load(Ordering::SeqCst) {
            let Some(&index) = self.todo.get(self.next.fetch_add(1, Ordering::SeqCst)) else {
                break;
            };
            let (id, transporter) = &self.listed[index];
            let ordinal = index + 1;
            self.metrics.page_start(ordinal, 1);
            self.metrics.page_stage(ordinal, "content");
            let mut result = Err(Error::new("routes_move_unanswered", 502));
            if *ready {
                let url = format!("{}{}", tab.origin, self.scope.detail_path(id));
                result = tab
                    .move_to(page, &url, ITINERARY, self.metrics, |text| {
                        owned_by(text, id, transporter)
                    })
                    .await;
                if result.is_ok() {
                    self.metrics.direct();
                }
            }
            if result.as_ref().err().is_some_and(|e| e.is_any(MOVE_FAILED)) {
                // Not moved, or not answered: load the itinerary's own page, which
                // leaves the tab showing an application to move within.
                if *ready {
                    tab.stop_pausing(page).await;
                    *ready = false;
                    self.metrics
                        .page_finish(ordinal, result.as_ref().err().map(|e| e.code.as_str()));
                    self.metrics.page_start(ordinal, 2);
                    self.metrics.page_stage(ordinal, "content");
                }
                result = tab
                    .itinerary_page(page, self.scope, (id, transporter), self.metrics)
                    .await;
                if result.is_ok() {
                    page.command("Fetch.enable", patterns(&[ITINERARY], "Response"))
                        .await?;
                    *ready = true;
                }
            }
            self.metrics
                .page_finish(ordinal, result.as_ref().err().map(|e| e.code.as_str()));
            let detail = result?;
            self.bytes.add(detail.len())?;
            let finished = self.done.fetch_add(1, Ordering::SeqCst) + 1;
            (self.progress)(
                15 + (75 * finished / self.listed.len().max(1)) as i64,
                format!("Reading itineraries ({finished}/{})", self.listed.len()),
            )
            .await?;
            read.push((
                index,
                ItineraryCapture {
                    id: id.clone(),
                    transporter_id: transporter.clone(),
                    detail: Compressed::of_text(&detail)?,
                },
            ));
        }
        Ok(read)
    }
}

#[cfg(test)]
#[path = "../../tests/backend/collections/routes/collect.rs"]
mod tests;
