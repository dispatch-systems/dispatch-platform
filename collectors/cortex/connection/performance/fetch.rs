//! Daily and weekly performance datasets over authenticated HTTP with the
//! browser's session. The station's scope is what discovery found for it last, kept
//! beside the profile, or found now. The API's address, and how it names this DSP, come
//! from the station's last publication, else from where it last answered for the
//! station; when there is neither, or nothing answers there, the overview page's own
//! first data request names them. Dataset reads take their turn at the account's gate
//! (`connection::gate`), and the browser closes as soon as the API has answered one.
use super::{Dataset, DatasetCapture, MAX_ROWS, Read};
use crate as cortex;
use crate::{
    connection::{
        self, Driver,
        gate::{self, Turn},
    },
    discovery::{CollectionRequest, Discovered, Scope, known},
};
use dispatch_core::{
    Error, Result,
    collection::{
        browser::{
            Pending, Run,
            http::{Http, Refusal},
        },
        metrics::Recorder,
    },
    db::{now, s},
    ensure,
    foundation::validate::token,
};
use serde_json::{Value, json};
use std::{
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};
use tokio::time::{Instant, sleep};

/// As much as one reply may hold once decompressed. The largest week seen was 2 MB.
const LIMIT: usize = 16 * 1024 * 1024;

/// Where the page sends its data requests, and how it names this DSP there.
pub(crate) struct Api {
    /// The origin and path up to the version segment.
    pub(crate) base: String,
    /// The `dsp` parameter, the DSP's code.
    pub(crate) dsp: String,
}
impl Api {
    fn address(&self, dataset: &Dataset, station: &str, from: &str, to: &str) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query
            .append_pair("dataSetId", dataset.id)
            .append_pair("dsp", &self.dsp)
            .append_pair("from", from);
        if let Some(program) = dataset.program {
            query.append_pair("program", program);
        }
        if dataset.station {
            query.append_pair("station", station);
        }
        query
            .append_pair("timeFrame", dataset.time_frame.as_str())
            .append_pair("to", to);
        format!("{}/getData?{}", self.base, query.finish())
    }
}
/// The error a refusal is. The page shares the session and the provider, so nothing
/// else can read a dataset the API refused; the job's next attempt asks again. A reply
/// longer than the reader takes is the source being too large, as too many rows are, which
/// asking again would meet again.
fn refused(refusal: Refusal, metrics: &Recorder) -> Error {
    match refusal {
        Refusal::Unavailable => Error::new("provider_unavailable", 502),
        Refusal::Unreadable(label @ "http_too_large") => {
            metrics.detail(label);
            Error::new(cortex::codes::PERFORMANCE_SOURCE_TOO_LARGE.as_str(), 502)
        }
        Refusal::Unreadable(label) => {
            metrics.detail(label);
            Error::new("performance_api_unreadable", 502)
        }
    }
}
/// The rows of a data reply for `dataset`: `tableData.<dataset>.rows`, each a JSON
/// object or a JSON string holding one. A reply without the dataset has no rows.
fn rows(dataset: &str, value: &Value) -> Result<Vec<Value>> {
    let invalid = || Error::new("performance_row_invalid", 502);
    let tables = value["tableData"].as_object().ok_or_else(invalid)?;
    let Some(table) = tables.get(dataset) else {
        return Ok(Vec::new());
    };
    let rows = table["rows"].as_array().ok_or_else(invalid)?;
    ensure(
        rows.len() <= MAX_ROWS,
        cortex::codes::PERFORMANCE_SOURCE_TOO_LARGE.as_str(),
        502,
    )?;
    rows.iter()
        .map(|row| {
            let row = match row {
                Value::String(text) => serde_json::from_str(text).map_err(|_| invalid())?,
                other => other.clone(),
            };
            ensure(row.is_object(), "performance_row_invalid", 502)?;
            Ok(row)
        })
        .collect()
}
/// The rows of `dataset` at `url`, asked at the account's gate: asked again after each
/// throttle while `turn` lasts. One that fails stops the turn, as it fails the read.
async fn read_rows(
    http: &Http,
    turn: &Turn,
    url: &str,
    referer: &str,
    dataset: &str,
    metrics: &Recorder,
) -> Result<Vec<Value>> {
    let read = async {
        let value = turn
            .ask("/performance/api/getData", || {
                http.json_with_status(url, referer, LIMIT)
            })
            .await?
            .map_err(|error| refused(error.refusal, metrics))?;
        rows(dataset, &value)
    };
    read.await.inspect_err(|_| turn.stop())
}
/// The API a data request names: its base address, the `dsp` code and the station.
fn data_request(url: &str, origin: &str) -> Result<(String, String, String)> {
    let incomplete = || Error::new("cortex_content_incomplete", 502);
    let url = url::Url::parse(url).map_err(|_| incomplete())?;
    ensure(
        url.origin().ascii_serialization() == origin,
        "cortex_scope_mismatch",
        502,
    )?;
    let segments: Vec<&str> = url.path().trim_matches('/').split('/').collect();
    ensure(
        segments.len() == 4
            && segments[..2] == ["performance", "api"]
            && token(segments[2], 32)
            && segments[3] == "getData",
        "cortex_content_incomplete",
        502,
    )?;
    let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
    let dsp = query
        .get("dsp")
        .filter(|value| token(value, 32))
        .ok_or_else(incomplete)?;
    Ok((
        format!("{origin}/performance/api/{}", segments[2]),
        dsp.clone(),
        query.get("station").cloned().unwrap_or_default(),
    ))
}
/// Where a collection's scope came from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Found {
    /// What discovery found for the station before, kept beside the profile.
    Known,
    /// Discovery, now.
    Discovered,
}
/// Whether `error` says what was read named another station, company or DSP than the
/// scope it was read for: a kept scope that did is found again.
pub(crate) fn mismatched(error: &Error) -> bool {
    [
        "cortex_scope_mismatch",
        "daily_performance_scope_mismatch",
        "weekly_scorecard_scope_mismatch",
        "dvic_scope_mismatch",
    ]
    .contains(&error.code.as_str())
}
/// Reading every dataset failed: the first error, and whether the API had answered
/// any read at that address.
struct Failed {
    error: Error,
    answered: bool,
}
impl From<Error> for Failed {
    fn from(error: Error) -> Self {
        Self {
            error,
            answered: false,
        }
    }
}
/// `read` of each index below `count`, `lanes` at once, each lane taking the next index as it
/// finishes one: what each lane read, by index, or the error the first read to fail met.
/// Once a read failed the whole has, so no lane takes another; reads already asked drain.
async fn in_lanes<T, F, Fut>(count: usize, lanes: usize, read: F) -> Vec<Result<Vec<(usize, T)>>>
where
    F: Fn(usize) -> Fut,
    Fut: Future<Output = Result<T>>,
{
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    futures_util::future::join_all((0..lanes).map(|_| async {
        let mut read_here = Vec::new();
        while !failed.load(Ordering::SeqCst) {
            let index = next.fetch_add(1, Ordering::SeqCst);
            if index >= count {
                break;
            }
            match read(index).await {
                Ok(value) => read_here.push((index, value)),
                // Only the first failure is the read's: those after it follow from it.
                Err(error) if !failed.swap(true, Ordering::SeqCst) => return Err(error),
                Err(_) => break,
            }
        }
        Ok(read_here)
    }))
    .await
}

impl Driver {
    /// Fetch.disable already resumes outstanding requests. Drain their queued
    /// notifications without issuing stale continueRequest commands, which retire
    /// the browser session on a protocol error.
    async fn drain_paused(&self) {
        let (Ok(browser), Ok(page)) = (self.browser(), self.page()) else {
            return;
        };
        while let Ok(event) = browser.event(&page.id).await {
            if event.is_null() {
                break;
            }
        }
    }
    /// Opens the overview for the provider identity discovery resolved, then accepts
    /// only a data request and settled page that still name that provider.
    pub(crate) async fn performance_api(
        &mut self,
        scope: &Scope,
        expected_dsp: &str,
        metrics: &Recorder,
    ) -> Result<Api> {
        self.ensure_page().await?;
        self.page()?
            .command(
                "Fetch.enable",
                json!({"patterns":[{"urlPattern":"*/performance/api/*getData*","requestStage":"Request"}]}),
            )
            .await?;
        let result = self.observe_api(scope, expected_dsp, metrics).await;
        let _ = self.page()?.command("Fetch.disable", json!({})).await;
        self.drain_paused().await;
        result
    }
    async fn observe_api(
        &mut self,
        scope: &Scope,
        expected_dsp: &str,
        metrics: &Recorder,
    ) -> Result<Api> {
        let address = {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query
                .append_pair("pageId", "dsp_dashboard_overview")
                .append_pair("station", &scope.station)
                .append_pair("companyId", &scope.provider);
            format!("{}/performance?{}", self.origin, query.finish())
        };
        self.page()?.start_navigation(&address).await?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let mut mismatched = false;
        let (base, dsp) = loop {
            ensure(
                Instant::now() < deadline,
                if mismatched {
                    "cortex_scope_mismatch"
                } else {
                    "cortex_content_incomplete"
                },
                502,
            )?;
            let event = self.browser()?.event(&self.page()?.id).await?;
            if event.is_null() {
                continue;
            }
            // Every paused request goes on, watched or not: the page must keep loading.
            let _ = self
                .page()?
                .command(
                    "Fetch.continueRequest",
                    json!({"requestId":event["requestId"]}),
                )
                .await;
            let url = s(&event["request"], "url");
            if event["request"]["method"] != "GET" || !url.contains("/getData") {
                continue;
            }
            let (base, dsp, station) = data_request(url, &self.origin)?;
            if station == scope.station && dsp.eq_ignore_ascii_case(expected_dsp) {
                break (base, dsp);
            }
            mismatched = true;
            metrics.detail(if station != scope.station {
                "station_mismatch"
            } else {
                "provider_mismatch"
            });
        };
        // Stop intercepting before waiting on the page: nothing else must be held up.
        self.page()?.command("Fetch.disable", json!({})).await?;
        self.drain_paused().await;
        // The page must settle on the exact provider discovery selected.
        let settled = Instant::now() + Duration::from_secs(15);
        loop {
            let frame = self.page()?.frame().await?;
            if let Ok(url) = url::Url::parse(s(&frame, "url"))
                && url.origin().ascii_serialization() == self.origin
            {
                let values: std::collections::HashMap<_, _> =
                    url.query_pairs().into_owned().collect();
                if let (Some(company), Some(station)) =
                    (values.get("companyId"), values.get("station"))
                    && token(company, 128)
                {
                    ensure(
                        company == &scope.provider && station == &scope.station,
                        "cortex_scope_mismatch",
                        502,
                    )?;
                    break;
                }
            }
            ensure(Instant::now() < settled, "cortex_content_incomplete", 502)?;
            sleep(Duration::from_millis(300)).await;
        }
        Ok(Api { base, dsp })
    }
    /// The API where the station's last publication read it, if that still names this
    /// origin and station.
    async fn saved_api(
        &self,
        scope: &Scope,
        expected_dsp: &str,
        run: &Run<'_>,
    ) -> Result<Option<Api>> {
        let saved = connection::kept(run, json!({"station": scope.station})).await?;
        let saved: Option<(String, String)> = serde_json::from_value(saved)?;
        Ok(saved.and_then(|(url, company_id)| {
            let (base, dsp, named) = data_request(&url, &self.origin).ok()?;
            (named == scope.station
                && company_id == scope.provider
                && dsp.eq_ignore_ascii_case(expected_dsp))
            .then_some(Api { base, dsp })
        }))
    }
    /// Parallel reads, `lanes` at once and no more than the account's gate admits,
    /// preserving the requested order; the first that fails fails them all, with the error
    /// of the first lane in order that met one. A read Cortex throttles is asked again
    /// once the account has cooled, within the turn's budget. The first answer shows the
    /// session and the address work, and with `close` the browser closes then: nothing
    /// after it needs a page.
    async fn read_all(
        &self,
        api: &Api,
        reads: &[Read],
        scope: &Scope,
        lanes: usize,
        close: bool,
        run: &Run<'_>,
    ) -> std::result::Result<Vec<(String, Vec<Value>)>, Failed> {
        let http = self.http().await?;
        let referer = format!("{}/performance", self.origin);
        let turn = Turn::of(&self.origin, &scope.provider, gate::job(run));
        let station = scope.station.as_str();
        let done = AtomicUsize::new(0);
        let answered = AtomicBool::new(false);
        let reporting = AtomicBool::new(false);
        let (http, referer, turn, done, answered, reporting) =
            (&http, &referer, &turn, &done, &answered, &reporting);
        let lanes = in_lanes(reads.len(), lanes, |index| async move {
            let read = &reads[index];
            let dataset = read.dataset;
            let url = api.address(dataset, station, &read.from, &read.to);
            let rows = read_rows(http, turn, &url, referer, dataset.id, run.metrics).await?;
            if !answered.swap(true, Ordering::SeqCst) && close {
                self.close_browser().await;
            }
            done.fetch_add(1, Ordering::SeqCst);
            // Each progress update is a database write, and the datasets finish
            // together: one write at a time shows the count, where one per lane would
            // hold every database slot the platform answers requests with.
            if !reporting.swap(true, Ordering::SeqCst) {
                let finished = done.load(Ordering::SeqCst);
                let written = run
                    .progress(
                        20 + (70 * finished / reads.len()) as i64,
                        format!("Reading performance datasets ({finished}/{})", reads.len()),
                    )
                    .await;
                reporting.store(false, Ordering::SeqCst);
                written?;
            }
            Ok((url, rows))
        })
        .await;
        let mut replies: Vec<Option<(String, Vec<Value>)>> = reads.iter().map(|_| None).collect();
        for lane in lanes {
            let lane = lane.map_err(|error| Failed {
                error,
                answered: answered.load(Ordering::SeqCst),
            })?;
            for (index, reply) in lane {
                replies[index] = Some(reply);
            }
        }
        let replies = replies
            .into_iter()
            .map(|reply| reply.ok_or_else(|| Error::new("performance_capture_invalid", 502)))
            .collect::<Result<Vec<_>>>()?;
        turn.finished();
        Ok(replies)
    }
    /// The scope `request` covers: what discovery found for its station before, unless
    /// `rediscover`, else what discovery finds now, kept for the next collections. On a day
    /// Cortex names no company yet, what was found over a week ago in the same service area
    /// covers it, and the read checks it as it does any kept scope.
    pub(crate) async fn scope_for(
        &mut self,
        request: &CollectionRequest,
        rediscover: bool,
        run: &Run<'_>,
    ) -> Result<(Scope, Found)> {
        if let CollectionRequest::Discover(discovery) = request
            && !rediscover
            && let Some(scope) = self.known.scope(discovery, now())
        {
            request.validate_scope(&scope)?;
            return Ok((scope, Found::Known));
        }
        let scope = match (self.discover(request, run.metrics).await?, request) {
            (Discovered::Unplanned(area), CollectionRequest::Discover(discovery))
                if !rediscover && let Some(scope) = self.known.last_scope(discovery, &area) =>
            {
                request.validate_scope(&scope)?;
                run.metrics.detail("known_scope_outdated");
                return Ok((scope, Found::Known));
            }
            (discovered, _) => discovered.scope()?,
        };
        // A scope that can't be kept is found again next time.
        if let CollectionRequest::Discover(discovery) = request
            && self.known.keep(discovery, &scope, now()).is_err()
        {
            run.metrics.detail("known_scope_unwritten");
        }
        Ok((scope, Found::Discovered))
    }
    /// What `read` reads for `request` in the scope `covers` asks for, with that scope. A
    /// scope whose read named another station, company or DSP is forgotten; one that was kept
    /// is found again, and read once more.
    pub(crate) async fn in_scope<R, T>(
        &mut self,
        request: &R,
        covers: &CollectionRequest,
        run: &Run<'_>,
        read: for<'a> fn(&'a mut Self, &'a R, &'a Scope, Found, &'a Run<'a>) -> Pending<'a, T>,
    ) -> Result<(T, Scope)> {
        let (scope, found) = self.scope_for(covers, false, run).await?;
        match read(self, request, &scope, found, run).await {
            Err(error) if mismatched(&error) => {
                let _ = self.known.forget(&scope.station);
                if found == Found::Discovered {
                    return Err(error);
                }
                run.metrics.detail("known_scope_mismatched");
                let (scope, found) = self.scope_for(covers, true, run).await?;
                Ok((read(self, request, &scope, found, run).await?, scope))
            }
            answer => Ok((answer?, scope)),
        }
    }
    /// Where the API last answered for `scope`'s company at its station, kept with its scope.
    pub(crate) fn known_api(&self, scope: &Scope, expected_dsp: &str) -> Option<Api> {
        let kept = self.known.api(scope)?;
        let (base, dsp, _) = data_request(
            &format!("{}/getData?dsp={}", kept.base, kept.dsp),
            &self.origin,
        )
        .ok()?;
        (base == kept.base && dsp.eq_ignore_ascii_case(expected_dsp)).then_some(Api { base, dsp })
    }
    /// Keeps where the API answered for `scope`, for the next collections.
    pub(crate) fn keep_api(&self, scope: &Scope, api: &Api, run: &Run<'_>) {
        let kept = known::Api {
            base: api.base.clone(),
            dsp: api.dsp.clone(),
        };
        if self.known.keep_api(scope, kept).is_err() {
            run.metrics.detail("known_scope_unwritten");
        }
    }
    /// Every read of `reads` for `scope`, `lanes` at once at most, with the company and DSP
    /// code the API named. A scope `found` by discovery now needs no page after the first
    /// answer; a kept one keeps the browser until what was read has been checked, so a
    /// mismatch can find the station again.
    pub(crate) async fn read_performance(
        &mut self,
        scope: &Scope,
        found: Found,
        expected_dsp: &str,
        reads: &[Read],
        lanes: usize,
        run: &Run<'_>,
    ) -> Result<(String, String, Vec<DatasetCapture>)> {
        run.progress(10, "Finding the performance API".into())
            .await?;
        let scope = scope.clone();
        let (mut api, mut saved) = match self.saved_api(&scope, expected_dsp, run).await? {
            Some(api) => (api, true),
            None => match self.known_api(&scope, expected_dsp) {
                Some(api) => (api, true),
                None => (
                    self.performance_api(&scope, expected_dsp, run.metrics)
                        .await?,
                    false,
                ),
            },
        };
        run.progress(20, "Reading performance datasets".into())
            .await?;
        let replies = loop {
            match self
                .read_all(&api, reads, &scope, lanes, found == Found::Discovered, run)
                .await
            {
                Ok(replies) => break replies,
                // Nothing answered where the last publication read: Cortex moved its
                // API, and the page names it again.
                Err(failed)
                    if saved
                        && !failed.answered
                        && failed.error.is(cortex::codes::PERFORMANCE_API_UNREADABLE) =>
                {
                    api = self
                        .performance_api(&scope, expected_dsp, run.metrics)
                        .await?;
                    saved = false;
                }
                Err(failed) => return Err(failed.error),
            }
        };
        self.keep_api(&scope, &api, run);
        let datasets = reads
            .iter()
            .zip(replies)
            .map(|(read, (source_url, rows))| DatasetCapture {
                id: read.dataset.id.into(),
                from: read.from.clone(),
                to: read.to.clone(),
                source_url,
                rows,
            })
            .collect();
        Ok((scope.provider, api.dsp, datasets))
    }
}

#[cfg(test)]
#[path = "../../tests/backend/performance.rs"]
mod tests;
