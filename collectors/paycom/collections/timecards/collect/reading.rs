//! Reading each employee's timecard: in the browser tab, rendered; over HTTP,
//! from the response, once `proof` allows; and the lanes that work through the roster.
use super::{
    PAGE_RETRY, UNSETTLED_PAGE, page_deadline,
    proof::{Direct, Proof, prove},
};
use crate::{
    codes,
    timecards::{Checkpoint, extract, projection},
};
use dispatch_core::{
    Error, Result,
    collection::{
        browser::{
            http::{Http, Refusal},
            page::Page,
        },
        metrics::Recorder,
    },
    db::s,
    ensure,
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    future::Future,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Duration,
};
use tokio::time::{Instant, sleep};

/// One employee's timecard for one pay period, as a job reads it.
pub(crate) struct Card<'a> {
    pub(crate) origin: &'a str,
    pub(crate) employee: &'a Value,
    pub(crate) period: &'a Value,
    /// Its place in the roster from 1, which its page's metrics go by; 0 when read alone.
    pub(crate) ordinal: usize,
    pub(crate) metrics: &'a Recorder,
}

pub(super) struct Queue<'a, F> {
    pub(super) employees: &'a [Value],
    pub(super) todo: Vec<usize>,
    pub(super) next: AtomicUsize,
    pub(super) stopped: AtomicBool,
    pub(super) progress: tokio::sync::Mutex<(usize, F)>,
    pub(super) origin: &'a str,
    pub(super) period: &'a Value,
    pub(super) metrics: &'a Recorder,
    pub(super) checkpoint: Option<&'a Checkpoint>,
    pub(super) token: &'a str,
    pub(super) direct: Direct,
}
impl<F, Fut> Queue<'_, F>
where
    F: FnMut(i64, String) -> Fut,
    Fut: Future<Output = Result<()>>,
{
    /// A lane in each open tab. Both finish even when one fails.
    pub(super) async fn tabs(
        &self,
        first: Reader<'_>,
        second: Option<Reader<'_>>,
    ) -> Vec<Result<BTreeMap<String, Vec<Value>>>> {
        let (first, second) = tokio::join!(self.lane(first), async {
            match second {
                Some(reader) => self.lane(reader).await,
                None => Ok(BTreeMap::new()),
            }
        });
        vec![first, second]
    }
    pub(super) async fn lane(&self, reader: Reader<'_>) -> Result<BTreeMap<String, Vec<Value>>> {
        let result = self.read_queue(reader).await;
        if result.is_err() {
            self.stopped.store(true, Ordering::SeqCst);
        }
        result
    }
    pub(super) async fn read_queue(
        &self,
        mut reader: Reader<'_>,
    ) -> Result<BTreeMap<String, Vec<Value>>> {
        let mut pages = BTreeMap::new();
        while !self.stopped.load(Ordering::SeqCst) {
            let Some(&index) = self.todo.get(self.next.fetch_add(1, Ordering::SeqCst)) else {
                break;
            };
            let employee = &self.employees[index];
            let card = Card {
                origin: self.origin,
                employee,
                period: self.period,
                ordinal: index + 1,
                metrics: self.metrics,
            };
            let records = match &mut reader {
                Reader::Tab(page) => read_timecard(page, &card, &self.direct).await?,
                Reader::Proving(page, http, proof) => prove(page, http, proof, &card).await?,
                Reader::Http(http) => read_http(http, &card, false).await?,
            };
            if let Some(checkpoint) = self.checkpoint {
                checkpoint
                    .save(self.token, employee, self.period, &records)
                    .await?;
            }
            pages.insert(s(employee, "code").to_owned(), records);
            if let Reader::Tab(page) | Reader::Proving(page, ..) = &reader {
                page.collect_garbage().await?;
            }
            let mut progress = self.progress.lock().await;
            progress.0 += 1;
            let done = progress.0;
            (progress.1)(
                20 + (done * 70 / self.employees.len()) as i64,
                format!("Reading timecards ({done} of {})", self.employees.len()),
            )
            .await?;
        }
        Ok(pages)
    }
}

/// How a lane reads each timecard.
pub(super) enum Reader<'r> {
    /// In the browser tab: rendered, or from the response once `Direct` allows.
    Tab(&'r mut Page),
    /// Rendered in the tab and read over HTTP; the rendered read is kept.
    Proving(&'r mut Page, &'r Http, &'r Proof),
    /// Over HTTP only, after the browser has closed.
    Http(&'r Http),
}

/// One timecard asked for over HTTP and extracted here. It supplies published data; a
/// verification only checks another read, at the verification address. An answer naming
/// another employee fails as a rendered read would; anything else unreadable sends the job
/// to its retry, which reads through the browser.
pub(crate) async fn read_http(
    http: &Http,
    card: &Card<'_>,
    verification: bool,
) -> Result<Vec<Value>> {
    let metrics = card.metrics;
    if !verification {
        metrics.page_start(card.ordinal, 1);
    }
    let unreadable = |label: &str| {
        metrics.detail(label);
        Error::new("provider_response_unreadable", 502)
    };
    let result = async {
        let answer = http
            .json_text(
                &answer_url(card, verification),
                &[("X-Requested-With".into(), "XMLHttpRequest".into())],
                &source_url(card.origin, card.employee, card.period),
                ANSWER_LIMIT,
            )
            .await
            .map_err(|error| match error.refusal {
                Refusal::Unavailable => Error::new("provider_unavailable", 502),
                Refusal::Unreadable(label) => unreadable(label),
            })?;
        if !verification {
            metrics.page_stage(card.ordinal, "extraction");
        }
        records(answer, card).await.map_err(|reason| match reason {
            extract::Unreadable::WrongEmployee => Error::new("timecard_extraction_failed", 502),
            extract::Unreadable::Invalid(label) => unreadable(label),
        })
    }
    .await;
    if !verification {
        metrics.page_finish(card.ordinal, result.as_ref().err().map(|e| e.code.as_str()));
        if result.is_ok() {
            metrics.direct();
        }
    }
    result
}

/// The records in Paycom's answer for one card, read off the threads serving requests.
async fn records(
    answer: String,
    card: &Card<'_>,
) -> std::result::Result<Vec<Value>, extract::Unreadable> {
    let code = s(card.employee, "code").to_owned();
    let period = card.period.clone();
    tokio::task::spawn_blocking(move || {
        let source = extract::Source {
            employee: &code,
            period: &period,
        };
        let record = extract::timecard(&answer, &source)?;
        projection::project(&record, &code).map_err(|error| {
            extract::Unreadable::Invalid(if error.is(codes::INVALID_TIMECARD_HOURS) {
                "invalid_timecard_hours"
            } else {
                "provider_hours_mismatch"
            })
        })
    })
    .await
    .map_err(|_| extract::Unreadable::Invalid("extraction_stopped"))?
}

pub(super) async fn read_timecard(
    page: &mut Page,
    card: &Card<'_>,
    direct: &Direct,
) -> Result<Vec<Value>> {
    let (ordinal, metrics) = (card.ordinal, card.metrics);
    // The answer the page asks for already holds the whole timecard, so once this job
    // has proven that, ask for it without rendering. Anything an answer cannot fully
    // validate still falls through to a rendered read.
    if direct.enabled() {
        metrics.page_start(ordinal, 1);
        match read_response(page, card, false).await {
            Ok(Some(records)) => {
                metrics.page_stage(ordinal, "extraction");
                metrics.direct();
                metrics.page_finish(ordinal, None);
                if !direct.sample.contains(&ordinal) {
                    return Ok(records);
                }
                let rendered = read_rendered(page, card, true).await?;
                // A punch can land between the two reads; only a response that
                // still disagrees with the rendered page is a provider mismatch.
                let agrees = rendered == records
                    || read_response(page, card, true)
                        .await?
                        .is_some_and(|again| again == rendered);
                ensure(agrees, "provider_response_mismatch", 502)?;
                metrics.spot_checked();
                return Ok(rendered);
            }
            Ok(None) => metrics.page_cancel(ordinal),
            Err(error) => {
                metrics.page_finish(ordinal, Some(&error.code));
                return Err(error);
            }
        }
    }
    let records = read_rendered(page, card, false).await?;
    direct.verify(page, card, &records).await?;
    Ok(records)
}

/// A rendered read with its one local retry. A verification read re-reads an
/// employee that already counts as completed, so only its failures are recorded.
pub(crate) async fn read_rendered(
    page: &mut Page,
    card: &Card<'_>,
    verification: bool,
) -> Result<Vec<Value>> {
    let (ordinal, metrics) = (card.ordinal, card.metrics);
    for attempt in 1..=2 {
        metrics.page_start(ordinal, attempt);
        let result = read_once(page, card, verification).await;
        if verification && result.is_ok() {
            metrics.page_cancel(ordinal);
        } else {
            metrics.page_finish(
                ordinal,
                result.as_ref().err().map(|error| error.code.as_str()),
            );
        }
        let retry = result
            .as_ref()
            .err()
            .is_some_and(|error| error.is_any(PAGE_RETRY));
        if attempt == 2 || !retry {
            return result;
        }
        // Only this page is reloaded. Authentication, throttling, extraction and
        // validation failures stay fail-closed and use the job policy if allowed.
        page.reset().await?;
        sleep(Duration::from_millis(1000 + (ordinal as u64 * 347 % 1000))).await;
    }
    unreachable!()
}

/// The provider's own timecard page for one employee and pay period. This is the
/// link retained with a publication; it carries identifiers only, never a session.
pub(crate) fn source_url(origin: &str, employee: &Value, period: &Value) -> String {
    format!(
        "{origin}/v4/cl/web.php/timecard/index?firstrefno={}&perioddates={}&formtype=SUMMARY",
        s(employee, "code"),
        s(period, "key")
    )
}

/// An address marked as this platform's read: `2` for one that only checks another read
/// of the same employee and publishes nothing new.
fn marked(address: &str, verification: bool) -> String {
    format!(
        "{address}&dispatch_timecards={}",
        if verification { 2 } else { 1 }
    )
}

/// The timecard page as a rendered read opens it.
fn timecard_url(card: &Card<'_>, verification: bool) -> String {
    marked(
        &source_url(card.origin, card.employee, card.period),
        verification,
    )
}

/// The timecard alone, as its page asks for it once it has loaded: the page itself comes
/// without one.
fn answer_url(card: &Card<'_>, verification: bool) -> String {
    marked(
        &format!(
            "{}/v4/cl/web.php/timecard/punch/generateTimeCard?eeCode={}&perioddates={}\
             &switchedPeriods=true",
            card.origin,
            s(card.employee, "code"),
            s(card.period, "key")
        ),
        verification,
    )
}
/// The most an answer may hold; one is some hundred kilobytes.
const ANSWER_LIMIT: usize = 2 * 1024 * 1024;

/// Ask for one timecard inside the authenticated tab, for its answer to be extracted here:
/// no provider script runs. `None` means "use a rendered read" (wrong origin, redirect,
/// unexpected response, or records that fail validation); only throttling and server errors
/// stop the job.
pub(super) async fn read_response(
    page: &Page,
    card: &Card<'_>,
    verification: bool,
) -> Result<Option<Vec<Value>>> {
    let source = answer_url(card, verification);
    let frame = page.frame().await?;
    if !s(&frame, "url").starts_with(&format!("{}/", card.origin))
        || !page.trusted(s(&frame, "url"))
    {
        return Ok(None);
    }
    let started = page
        .evaluate(&format!(
            r#"(()=>{{globalThis.dispatchTimecard=null;(async()=>{{try{{
            const response=await fetch({source},{{credentials:'include',redirect:'error',cache:'no-store',
                headers:{{'X-Requested-With':'XMLHttpRequest'}},signal:AbortSignal.timeout(30000)}});
            if(response.status===429||response.status>=500)throw 'unavailable';
            if(response.status!==200||!/^application\/json(?:;|$)/i.test(response.headers.get('content-type')||'')||!response.body)throw 'response';
            const reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{{fatal:true}});let answer='',size=0;
            for(;;){{const part=await reader.read();if(part.done)break;size+=part.value.byteLength;if(size>{ANSWER_LIMIT}){{await reader.cancel();throw 'response';}}answer+=decoder.decode(part.value,{{stream:true}});}}
            answer+=decoder.decode();globalThis.dispatchTimecard={{answer}};
          }}catch(error){{globalThis.dispatchTimecard={{unavailable:error==='unavailable'}};}}}})();return true;}})()"#,
            source = json!(source)
        ))
        .await;
    if started.is_err() {
        return Ok(None);
    }
    let deadline = Instant::now() + Duration::from_secs(35);
    let outcome = loop {
        if Instant::now() >= deadline {
            return Ok(None);
        }
        match page.evaluate("globalThis.dispatchTimecard").await {
            Ok(value) if !value.is_null() => break value,
            Ok(_) => sleep(Duration::from_millis(100)).await,
            Err(_) => return Ok(None),
        }
    };
    let _ = page.evaluate("delete globalThis.dispatchTimecard").await;
    ensure(outcome["unavailable"] != true, "provider_unavailable", 502)?;
    match outcome["answer"].as_str() {
        Some(answer) => Ok(records(answer.to_owned(), card).await.ok()),
        None => Ok(None),
    }
}

/// What a page has shown across polls while it settles.
#[derive(Default)]
pub(super) struct Settling {
    /// The valid records it last read as, and since when.
    candidate: Option<(Vec<Value>, Instant)>,
    /// Since when it has had nothing left to load and no table.
    missing_since: Option<Instant>,
}
impl Settling {
    /// `records`, once the page has read as them for long enough to trust.
    pub(super) fn stable(&mut self, records: Vec<Value>) -> Option<Vec<Value>> {
        match &self.candidate {
            Some((previous, since)) if *previous == records => {
                (since.elapsed() >= Duration::from_millis(750)).then_some(records)
            }
            _ => {
                self.candidate = Some((records, Instant::now()));
                None
            }
        }
    }
    /// The page has no table and nothing left to load: a failure once that has lasted.
    pub(super) fn missing(&mut self) -> Result<()> {
        let since = self.missing_since.get_or_insert_with(Instant::now);
        ensure(
            since.elapsed() < Duration::from_secs(3),
            "provider_content_missing",
            502,
        )
    }
}

pub(super) async fn read_once(
    page: &Page,
    card: &Card<'_>,
    verification: bool,
) -> Result<Vec<Value>> {
    let (ordinal, metrics) = (card.ordinal, card.metrics);
    let source = timecard_url(card, verification);
    page.monitor_loading().await?;
    let previous_loader = page.start_navigation(&source).await?;
    let started = Instant::now();
    let mut content_started = None;
    let mut settling = Settling::default();
    loop {
        page_deadline(started, content_started, Instant::now())?;
        let frame = page.navigation(&previous_loader).await?;
        if frame.is_null() {
            sleep(Duration::from_millis(200)).await;
            continue;
        }
        ensure(
            s(&frame, "url") == "about:blank" || page.trusted(s(&frame, "url")),
            "authentication_failed",
            409,
        )?;
        if s(&frame, "loaderId") != previous_loader && s(&frame, "url") != "about:blank" {
            // A completed redirect away from the requested employee cannot be
            // mistaken for a slowly rendering timecard (including same-origin login).
            ensure(s(&frame, "url") == source, "authentication_failed", 409)?;
            content_started.get_or_insert_with(Instant::now);
            metrics.page_stage(ordinal, "content");
            match page.evaluate("({parsed:document.readyState!=='loading',\
                complete:document.readyState==='complete',present:!!document.querySelector('#tbltimesheet')\
                &&!!document.querySelector('#periodtotals'),login:!document.querySelector('#tbltimesheet')\
                &&Array.from(document.querySelectorAll('input[type=password]'))\
                .some(e=>e.offsetParent!==null&&e.getClientRects().length>0),\
                status:performance.getEntriesByType('navigation')[0]?.responseStatus||0})").await {
                Ok(value) => {
                    let status = value["status"].as_u64().unwrap_or(0);
                    ensure(![401,403].contains(&status) && value["login"] != true, "authentication_failed", 409)?;
                    ensure(status != 429 && status < 500, "provider_unavailable", 502)?;
                    let loading = page.loading(s(&frame,"loaderId")).await?;
                    metrics.page_loading(ordinal, loading["pending"].as_u64().map(|n| n as usize),
                        if value["complete"] == true { "complete" } else if value["parsed"] == true { "interactive" } else { "loading" });
                    if value["complete"] == true && value["present"] == true
                        && (loading["known"] != true || loading["pending"] == 0) { break; }
                    let quiet = loading["known"] == true && loading["failed"] == false
                        && loading["pending"] == 0 && loading["quietMs"].as_u64().unwrap_or(0) >= 750;
                    if value["parsed"] == true && value["present"] == true && quiet {
                        // Validate the actual data, then require it to remain stable
                        // across polls. Images/fonts do not hold up a valid timecard.
                        match super::extract(page, card, &source).await {
                            Ok(records) => {
                                if let Some(records) = settling.stable(records) {
                                    metrics.page_stage(ordinal, "extraction");
                                    if value["complete"] != true { metrics.early_ready(); }
                                    return Ok(records);
                                }
                            }
                            Err(error) if value["complete"] == true => return Err(error),
                            Err(error) if error.is_any(UNSETTLED_PAGE) => {settling.candidate = None;}
                            Err(error) => return Err(error),
                        }
                    } else { settling.candidate = None; }
                    // A script may bring the table once the page has loaded: only a page with
                    // nothing left to load is missing it.
                    if value["complete"] == true && value["present"] != true
                        && loading["pending"].as_u64().unwrap_or(0) == 0 {
                        settling.missing()?;
                    } else { settling.missing_since = None; }
                }
                Err(error) if error.is(dispatch_core::Code::BrowserNavigationPending) => (),
                Err(error) => return Err(error),
            }
        }
        sleep(Duration::from_millis(200)).await;
    }
    metrics.page_stage(ordinal, "extraction");
    super::extract(page, card, &source).await
}
