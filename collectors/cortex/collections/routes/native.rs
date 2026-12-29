//! A day's routes read with no browser, from the session a browser signed in: every read
//! signed here as the application signs it, with the key the list's own page carries.
//!
//! Cortex signs each data request for its method, address, query, session and moment with
//! a key the list's page holds in its state (`hmacSession`). The page is read for it once,
//! and once more when Cortex refuses a signature made with it or keeps sending the session
//! to sign in; a page without a key, or one that sends the session to sign in itself, ends
//! the read. The lists come first, both at once, each asked again while Cortex is briefly
//! unavailable or redirects; then every itinerary the list names, a few at a time, each asked
//! for gzipped, decoded and checked for its driver once, away from the threads serving
//! requests, while the next downloads. Whatever failed is asked once more; what Cortex
//! throttled is asked again after each cooldown, fewer at a time. Every request waits its
//! place at the account's gate (`connection::gate`), which every reader of the account on
//! this server shares, so a throttle one of them meets cools and narrows them all. A day is
//! read whole, both lists and every itinerary, or not at all; a reader that needs less of it
//! asks for its lists alone, or for some of its itineraries.
use super::capture::{
    Capture, Compressed, Encoding, ItineraryCapture, Lists, MAX_BODY, Mode, Request,
    itineraries_listed,
};
use super::outline::Outline;
use super::protocol::{
    CaptureBudget, ITINERARY, ROUTE_SUMMARIES, SUMMARIES, TR_DETAILS, itinerary_path, owned_by,
    parsed,
};
use crate as cortex;
use crate::connection::{
    CAPTCHA, captcha,
    gate::{self, Authority, Budget, Gate},
};
use crate::discovery::Scope;
use base64::{Engine, engine::general_purpose::STANDARD};
use dispatch_core::{
    Error, Result,
    collection::{
        browser::http::{Http, Refusal, SignedIn, Wire, WireError},
        readers,
    },
    db::now,
    ensure,
    foundation::{clock, observability},
};
use futures_util::stream::{self, StreamExt};
use hmac::{Hmac, KeyInit, Mac};
use serde_json::{Value, json};
use std::{
    future::Future,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::Notify,
    time::{Instant, timeout_at},
};

/// Rounds of itineraries a read asks for at most, so one Cortex throttles with no delay ends.
const ROUNDS: usize = 12;
/// Times a list is asked for while Cortex is briefly unavailable or redirects.
const LIST_ATTEMPTS: u32 = 3;
/// How long Cortex is left before a read is asked for again, times the attempts so far.
const RETRY_PAUSE: Duration = Duration::from_secs(2);
/// As much as the list's page may be. It was 727 KB.
const PAGE_LIMIT: usize = 8 * 1024 * 1024;
/// As long as the key or the session it names may be.
const KEY_BYTES: usize = 1024;
/// The application's name for itself, on every request it signs.
const USER_REF: &str = "cortex-webapp-user";

/// One task asked of Cortex's `trDetails` endpoint.
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
pub struct TaskDetailQuery {
    pub tr_id: String,
    pub task_type: String,
}

/// Tote bag label, customer delivery notes, and access codes returned by `trDetails`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskDetail {
    pub task_type: Option<String>,
    pub tr_id: String,
    pub bag: Option<String>,
    pub notes: Vec<String>,
    pub access_codes: Vec<String>,
}

/// The itineraries a reader wants of a day, each by its id and driver, as it finds them in the
/// day's list, which it is handed whole. Its error ends the read.
pub type Wanted<'a> = dyn Fn(&Value) -> Result<Vec<(String, String)>> + Send + Sync + 'a;
/// What a read asks of Cortex with one key.
type Asked<'r, T> = Pin<Box<dyn Future<Output = std::result::Result<T, Failure>> + Send + 'r>>;

/// Why a day was not read with no browser.
#[derive(Debug)]
pub enum Failure {
    /// The list's page carried no key to sign with.
    NoKey,
    /// Cortex refused what a key fresh from the page signed.
    Refused,
    /// Cortex sends the session to sign in: it has ended.
    SignedOut,
    /// Cortex asked for a cooldown. Neither signing again nor opening a page helps it.
    Throttled(Error),
    /// Nothing more may be asked: the caller withdrew or changed its authority while a read was
    /// waiting, or Cortex asks for a person.
    Stopped(Error),
    /// Cortex did not answer every read, or answered what the day cannot be read from; the
    /// error says which.
    Unavailable(Error),
    /// A response or the assembled day failed the collection's checks.
    Invalid,
}
impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Unavailable(error)
    }
}
impl Failure {
    /// What a job's metrics call it.
    pub fn label(&self) -> &'static str {
        match self {
            Self::NoKey => "routes_native_no_key",
            Self::Refused => "routes_native_refused",
            Self::SignedOut => "routes_native_signed_out",
            Self::Throttled(_) => "routes_native_throttled",
            Self::Stopped(_) => "routes_native_stopped",
            Self::Unavailable(_) => "routes_native_unavailable",
            Self::Invalid => "routes_native_invalid",
        }
    }
    /// A stop, then throttling, ends the attempt before another key or browser is asked for.
    /// Otherwise a refusal says the key, a redirect the session, before a single unread response.
    fn worse(self, other: Self) -> Self {
        let rank = |failure: &Self| match failure {
            Self::Stopped(_) => 0,
            Self::Throttled(_) => 1,
            Self::Refused => 2,
            Self::SignedOut => 3,
            _ => 4,
        };
        if rank(&other) < rank(&self) {
            other
        } else {
            self
        }
    }
}
impl From<Refusal> for Failure {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Unreadable("http_refused") => Self::Refused,
            Refusal::Unreadable("http_redirected") => Self::SignedOut,
            Refusal::Unreadable(CAPTCHA) => Self::Stopped(captcha()),
            Refusal::Unreadable("http_too_large") => {
                Self::Unavailable(Error::new("routes_source_too_large", 502))
            }
            Refusal::Unavailable => Self::Unavailable(Error::new("provider_unavailable", 502)),
            Refusal::Unreadable(_) => {
                Self::Unavailable(Error::new("cortex_content_incomplete", 502))
            }
        }
    }
}

/// The key Cortex signs a session's requests with, and the session it names.
#[derive(Clone)]
struct Key {
    secret: String,
    session: String,
}
impl Key {
    /// The page's `hmacSession` state, from its HTML alone.
    fn of_page(html: &str) -> Option<Self> {
        let at = html.find("\"hmacSession\":")?;
        let open = html[at..].find('{')? + at;
        let state = serde_json::Deserializer::from_str(&html[open..])
            .into_iter::<Value>()
            .next()?
            .ok()?;
        let fit = |value: &Value| {
            value
                .as_str()
                .filter(|text| {
                    (1..=KEY_BYTES).contains(&text.len())
                        && text.bytes().all(|b| b.is_ascii_graphic())
                })
                .map(str::to_owned)
        };
        Some(Self {
            secret: fit(&state["sessionKey"])?,
            session: fit(&state["sessionId"])?,
        })
    }
    /// The address and headers of a GET of `endpoint` with `params`, signed as the
    /// application signs it.
    fn sign(
        &self,
        origin: &str,
        endpoint: &str,
        params: &[(&str, &str)],
    ) -> (String, Vec<(String, String)>) {
        self.sign_method("GET", origin, endpoint, params)
    }
    /// The address and headers of a signed Cortex execution request: method, path, the
    /// query sorted by name, the session and the moment, with the session's key.
    fn sign_method(
        &self,
        method: &str,
        origin: &str,
        endpoint: &str,
        params: &[(&str, &str)],
    ) -> (String, Vec<(String, String)>) {
        let mut sorted = params.to_vec();
        sorted.sort_by_key(|(name, _)| *name);
        let query = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(sorted)
            .finish();
        let stamp = now().to_string();
        let canonical = [
            method,
            endpoint,
            &query,
            &format!("x-cortex-session:{}", self.session),
            &format!("x-cortex-timestamp:{stamp}"),
            "",
            "x-cortex-session;x-cortex-timestamp",
        ]
        .join("\n");
        let mut mac = <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(self.secret.as_bytes())
            .expect("HMAC takes a key of any length");
        mac.update(canonical.as_bytes());
        let url = if query.is_empty() {
            format!("{origin}{endpoint}")
        } else {
            format!("{origin}{endpoint}?{query}")
        };
        (
            url,
            vec![
                ("user-ref".into(), USER_REF.into()),
                (
                    "x-cortex-hmac-signature".into(),
                    STANDARD.encode(mac.finalize().into_bytes()),
                ),
                ("x-cortex-session".into(), self.session.clone()),
                ("x-cortex-timestamp".into(), stamp),
            ],
        )
    }
}

/// What `read` makes of a body decoded within `limit`, away from the threads serving requests.
async fn decoded<T: Send + 'static>(
    wire: Wire,
    limit: usize,
    read: impl FnOnce(String) -> Result<T> + Send + 'static,
) -> std::result::Result<T, Failure> {
    tokio::task::spawn_blocking(move || -> std::result::Result<T, Failure> {
        Ok(read(wire.into_text(limit)?)?)
    })
    .await
    .map_err(|_| Failure::Unavailable(Error::new("cortex_content_incomplete", 502)))?
}
/// An itinerary's body `check`ed as text and kept compressed, as it came when it came so, away
/// from the threads serving requests: its text lives only for the check.
async fn detail(
    wire: Wire,
    limit: usize,
    pack: fn(&str) -> Result<Compressed>,
    check: impl FnOnce(&str) -> std::result::Result<(), Failure> + Send + 'static,
) -> std::result::Result<Compressed, Failure> {
    tokio::task::spawn_blocking(move || -> std::result::Result<Compressed, Failure> {
        let (text, gzip) = wire.into_parts(limit)?;
        check(&text)?;
        Ok(match gzip {
            Some(body) => Compressed {
                encoding: Encoding::Gzip,
                body,
                bytes: text.len(),
            },
            None => pack(&text)?,
        })
    })
    .await
    .map_err(|_| Failure::Unavailable(Error::new("cortex_content_incomplete", 502)))?
}
/// Whether asking again may help: Cortex was briefly unavailable, or redirected for a
/// moment, as it once did every request of a poll.
fn passing(failure: &Failure) -> bool {
    match failure {
        Failure::Throttled(_) | Failure::SignedOut => true,
        Failure::Unavailable(error) => error.is(dispatch_core::Code::ProviderUnavailable),
        _ => false,
    }
}

/// What a read meets of the account's throttling: its gate, which every reader of the account
/// shares, what the read may still wait on it, and the requests Cortex throttled during it.
pub(super) struct Throttle {
    pub(super) gate: Arc<Gate>,
    budget: Budget,
    deadline: Option<Instant>,
    /// Requests Cortex throttled during the read under way.
    refused: AtomicU64,
    /// Told once Cortex asks for a person, which ends the read.
    person: Notify,
}
impl Throttle {
    /// A read's, at the gate of `provider`, a company on Cortex, at `origin`.
    pub(super) fn of(origin: &str, provider: &str) -> Self {
        Self {
            gate: gate::of(origin, provider),
            budget: Budget::whole(),
            deadline: None,
            refused: AtomicU64::new(0),
            person: Notify::new(),
        }
    }
    fn failure(&self) -> Failure {
        Failure::Throttled(gate::throttled())
    }
    pub(super) fn refused(&self, endpoint: &'static str, error: WireError) -> Failure {
        observability::event(
            "warn",
            "cortex.routes_read_failed",
            json!({"endpoint":endpoint,"status":error.status,"downloads":self.gate.width(),
                "retryAfterMs":error.retry_after.map(|d|d.as_millis().min(u64::MAX as u128) as u64)}),
        );
        if matches!(error.refusal, Refusal::Unreadable(CAPTCHA)) {
            self.person.notify_one();
        }
        if error.status != Some(429) {
            return error.refusal.into();
        }
        self.refused.fetch_add(1, Ordering::Relaxed);
        self.gate
            .throttled(error.retry_after.unwrap_or(gate::PAUSE));
        self.failure()
    }
    /// A request's place among the account's, which a throttle met while it waited for one
    /// ends. Each asks `check` again as it is admitted, just before it is sent: its authority
    /// to read with this session may have gone while it waited, or while the request before
    /// it was answered.
    async fn admitted(&self, check: &Authority) -> std::result::Result<gate::Admitted, Failure> {
        if self.gate.cooling() {
            return Err(self.failure());
        }
        let admitted = self.gate.admit().await;
        check().await.map_err(Failure::Stopped)?;
        if self.gate.cooling() {
            return Err(self.failure());
        }
        if self.deadline.is_some_and(|until| Instant::now() >= until) {
            return Err(Failure::Stopped(Error::new("provider_unavailable", 503)));
        }
        Ok(admitted)
    }

    // The caller's outer timeout also covers admission and validation. Only a
    // timeout while actually downloading is evidence of a provider failure.
    async fn download(
        &self,
        wire: impl Future<Output = std::result::Result<Wire, WireError>>,
    ) -> std::result::Result<Wire, WireError> {
        match self.deadline {
            None => wire.await,
            Some(until) => timeout_at(until, wire)
                .await
                .map_err(|_| Refusal::Unavailable)?,
        }
    }

    /// `admitted`, for a reader that cannot wait where it stands: a place free now, or none.
    /// A cooldown under way, or one passed that no read has waited out yet, ends it as
    /// throttled.
    pub(super) async fn admitted_now(
        &self,
        check: &Authority,
    ) -> std::result::Result<Option<gate::Admitted>, Failure> {
        if self.gate.cooldown().is_some() {
            return Err(self.failure());
        }
        let Some(admitted) = self.gate.admit_now() else {
            return Ok(None);
        };
        check().await.map_err(Failure::Stopped)?;
        if self.gate.cooldown().is_some() {
            return Err(self.failure());
        }
        Ok(Some(admitted))
    }
    /// Waits out a cooldown at the gate within the read's budget: whether there was one.
    pub(super) async fn wait(&self) -> std::result::Result<bool, Failure> {
        self.budget
            .wait(&self.gate)
            .await
            .map_err(Failure::Throttled)
    }
}

/// A DSP's routes read over plain HTTP with its session, keeping the key between reads.
pub struct Native {
    traffic: Option<super::Traffic>,
    http: Arc<Http>,
    origin: String,
    key: Option<Key>,
    /// The gate of the account it last read, and what that read met of its throttling.
    throttle: Option<Throttle>,
}
impl Native {
    /// A reader carrying `session`: the cookies and user agent a browser signed in with.
    pub fn new(session: &SignedIn) -> Result<Self> {
        let http = Http::with_session(session, &cortex::HOSTS)?;
        Ok(Self::reading(http, &session.origin))
    }
    /// A reader on the session `http` carries for `origin`: a cookie Cortex renews as it reads
    /// is `http`'s too.
    pub(crate) fn sharing(http: &Http, origin: &str) -> Result<Self> {
        Ok(Self::reading(http.sharing_session()?, origin))
    }
    fn reading(http: Http, origin: &str) -> Self {
        Self {
            traffic: None,
            http: Arc::new(http),
            origin: origin.to_owned(),
            key: None,
            throttle: None,
        }
    }
    /// Include the native requests of this reader and its followers in the DSP's counts.
    pub fn measure_into(&mut self, traffic: &super::Traffic) {
        self.traffic = Some(traffic.clone());
    }

    /// What the last read met, as its record counts it: the requests Cortex throttled
    /// (`throttled`), and how many requests the account's gate admits at once since
    /// (`downloads`). Nothing for a read at full width that met no throttle.
    pub fn counts(&self) -> Vec<(&'static str, u64)> {
        let Some(throttle) = &self.throttle else {
            return Vec::new();
        };
        let mut counts = Vec::new();
        let refused = throttle.refused.load(Ordering::Relaxed);
        if refused > 0 {
            counts.push(("throttled", refused));
        }
        if throttle.gate.narrowed() {
            counts.push(("downloads", throttle.gate.width() as u64));
        }
        counts
    }
    /// A throttle's cooldown still belongs to this reader, even if it elapsed since a
    /// cancelled read. Keep the reader rather than reopening a browser before observing it.
    pub fn has_cooldown(&self) -> bool {
        self.throttle
            .as_ref()
            .is_some_and(|throttle| throttle.gate.cooldown().is_some())
    }
    /// The day `scope` names as `mode` reads it, whole: both lists and every itinerary they
    /// name, each checked as it arrives. Its caller checks the assembled day.
    pub(super) async fn read(
        &mut self,
        scope: &Scope,
        mode: Mode,
        check: &Authority,
    ) -> std::result::Result<Capture, Failure> {
        self.keyed(scope, check, None, None, move |reading| {
            Box::pin(reading.day(mode))
        })
        .await
    }
    /// The two lists alone of the day `request` names, in `scope`, checked: for a reader that
    /// asks often how far along each route is, as a live one does.
    pub async fn read_lists(
        &mut self,
        scope: &Scope,
        request: &Request,
        check: &Authority,
    ) -> std::result::Result<Lists, Failure> {
        let lists = self
            .keyed(scope, check, None, None, |reading| {
                Box::pin(reading.lists())
            })
            .await?;
        lists.validate(request).map_err(|_| Failure::Invalid)?;
        Ok(lists)
    }
    /// A second reader for an opened route. Shares the live reader's HTTP session and
    /// starts with its key, but never takes that key away from a scheduled read.
    pub fn following(&self) -> Self {
        Self {
            traffic: self.traffic.clone(),
            http: self.http.clone(),
            origin: self.origin.clone(),
            key: self.key.clone(),
            throttle: None,
        }
    }

    /// Only the itinerary a current, checked list already named. The caller rechecks
    /// that list and the member's authority at admission. No list request, browser or
    /// batch retry. A throttle leaves the account gate cooling for the scheduled reader.
    pub async fn read_one(
        &mut self,
        scope: &Scope,
        check: &Authority,
        id: &str,
        transporter: &str,
        until: Instant,
    ) -> std::result::Result<ItineraryCapture, Failure> {
        use super::capture::token;
        if !token(id, 128) || !token(transporter, 64) || matches!(id, "." | "..") {
            return Err(Failure::Invalid);
        }
        let pair = (id.to_owned(), transporter.to_owned());
        self.keyed(scope, check, None, Some(until), move |reading| {
            let pair = pair.clone();
            Box::pin(async move {
                let wire = reading.itinerary_wire(&pair.0, MAX_BODY).await?;
                let scope = reading.scope.clone();
                let (id, transporter) = pair.clone();
                let detail = detail(wire, MAX_BODY, Compressed::temporary, move |text| {
                    Outline::check(text, &id, &transporter, Some(&scope)).map_err(Into::into)
                })
                .await?;
                Ok(ItineraryCapture {
                    id: pair.0,
                    transporter_id: pair.1,
                    detail,
                })
            })
        })
        .await
    }

    /// Whether the account gate for `scope` is currently cooling down or narrowed by a throttle.
    /// Background callers check this before scheduling opportunistic reads.
    pub fn gate_constrained(&self, scope: &Scope) -> bool {
        let gate = gate::of(&self.origin, &scope.provider);
        gate.cooling() || gate.narrowed()
    }

    /// One live fleet request. The caller supplies only IDs in its authorized roster.
    pub async fn read_locations(
        &mut self,
        scope: &Scope,
        check: &Authority,
        ids: &[String],
    ) -> std::result::Result<Value, Failure> {
        if ids.is_empty()
            || ids.len() > super::MAX_ITINERARIES
            || !ids.iter().all(|id| super::token(id, 64))
        {
            return Err(Failure::Invalid);
        }
        let body = json!({"serviceAreaId":scope.service_area_id,"transporterIds":ids}).to_string();
        self.keyed(scope, check, None, None, move |reading| {
            let body = body.clone();
            Box::pin(async move {
                const LIMIT: usize = 1024 * 1024;
                let wire = reading
                    .post_json(super::protocol::LOCATIONS, body, LIMIT)
                    .await?;
                decoded(wire, LIMIT, |text| parsed(&text, "transportersLocation")).await
            })
        })
        .await
    }

    /// Reads tote bags, customer notes, and access codes for `tasks` on one RMS route via
    /// `POST /operations/execution/api/tasks/trDetails`, sharing the account throttle gate.
    pub async fn read_task_details(
        &mut self,
        scope: &Scope,
        check: &Authority,
        rms_route_id: &str,
        tasks: &[TaskDetailQuery],
        until: Instant,
    ) -> std::result::Result<Vec<TaskDetail>, Failure> {
        use super::capture::token;
        if tasks.is_empty() {
            return Ok(Vec::new());
        }
        if !token(rms_route_id, 128) {
            return Err(Failure::Invalid);
        }
        let entries: Vec<Value> = tasks
            .iter()
            .filter(|q| token(&q.tr_id, 128) && token(&q.task_type, 64))
            .map(|q| json!({ "trId": q.tr_id, "taskType": q.task_type }))
            .collect();
        if entries.is_empty() {
            return Ok(Vec::new());
        }
        let body = json!({
            "documentId": rms_route_id,
            "documentType": "RMSRoute",
            "trIdAndTaskTypes": entries,
        })
        .to_string();
        self.keyed(scope, check, None, Some(until), move |reading| {
            let body = body.clone();
            Box::pin(async move {
                let wire = reading.post_json(TR_DETAILS, body, MAX_BODY).await?;
                decoded(wire, MAX_BODY, parse_task_details).await
            })
        })
        .await
    }

    /// The day's list for `scope`, and of its itineraries those `wanted` picks from it, each
    /// its driver's: for a reader that needs only some routes of a day, as the meal collection
    /// does.
    pub async fn read_some(
        &mut self,
        scope: &Scope,
        check: &Authority,
        wanted: &Wanted<'_>,
    ) -> std::result::Result<Vec<ItineraryCapture>, Failure> {
        self.keyed(scope, check, Some(wanted), None, |reading| {
            Box::pin(reading.some())
        })
        .await
    }
    /// What `ask` reads of `scope`'s day with the key the list's page carries, at the
    /// account's gate: the page asked for its key once more when Cortex refuses what it
    /// signed or sends the session to sign in.
    async fn keyed<T>(
        &mut self,
        scope: &Scope,
        check: &Authority,
        wanted: Option<&Wanted<'_>>,
        deadline: Option<Instant>,
        ask: impl for<'r> Fn(&'r Reading<'r>) -> Asked<'r, T>,
    ) -> std::result::Result<T, Failure> {
        let started_at = now();
        self.throttle = Some(Throttle {
            deadline,
            ..Throttle::of(&self.origin, &scope.provider)
        });
        let throttle = self.throttle.as_ref().expect("the read's throttle");
        throttle.wait().await?;
        check().await.map_err(Failure::Stopped)?;
        let mut asked_again = false;
        loop {
            // A map click can cancel an opportunistic read. Borrow the key
            // through the await so only a real rejection discards it.
            if self.key.is_none() {
                self.key = Some(self.page_key(scope, throttle, check).await?);
            }
            let reading = Reading {
                traffic: self.traffic.as_ref(),
                http: &self.http,
                origin: &self.origin,
                key: self.key.as_ref().expect("page key"),
                scope,
                referer: format!("{}{}", self.origin, scope.list_path()),
                historical: historical(scope),
                throttle,
                check,
                wanted,
                started_at,
                bytes: CaptureBudget::default(),
            };
            let read = tokio::select! {
                biased;
                read = ask(&reading) => read,
                // Whatever else it waits on then, as a cooldown or a list to ask again.
                _ = throttle.person.notified() => Err(Failure::Stopped(captcha())),
            };
            match read {
                // The page is asked once more: Cortex stopped accepting its key, or sends the
                // session to sign in, which the page then shows.
                Err(reason @ (Failure::Refused | Failure::SignedOut)) => {
                    self.key = None;
                    if asked_again {
                        return Err(reason);
                    }
                    asked_again = true;
                }
                result => {
                    if result.is_ok() && throttle.refused.load(Ordering::Relaxed) == 0 {
                        throttle.gate.read_clean();
                    }
                    return result;
                }
            }
        }
    }
    /// The key the list's page carries. A page that sends the session to sign in, or is
    /// not the console's own, has none because the session ended.
    async fn page_key(
        &self,
        scope: &Scope,
        throttle: &Throttle,
        check: &Authority,
    ) -> std::result::Result<Key, Failure> {
        let url = format!("{}{}", self.origin, scope.list_path());
        let referer = format!("{}/", self.origin);
        let _admitted = throttle.admitted(check).await?;
        let html = match super::traffic::measure(
            self.traffic.as_ref(),
            "key",
            0,
            throttle.download(self.http.wire(&url, "text/html", &[], &referer, PAGE_LIMIT)),
        )
        .await
        {
            Ok(wire) => decoded(wire, PAGE_LIMIT, Ok).await?,
            Err(error) => {
                return Err(
                    match throttle.refused("/operations/execution/itineraries", error) {
                        Failure::Refused | Failure::SignedOut => Failure::SignedOut,
                        failure => failure,
                    },
                );
            }
        };
        match Key::of_page(&html) {
            Some(key) => Ok(key),
            None if crate::connection::console(&html) => Err(Failure::NoKey),
            None => Err(Failure::SignedOut),
        }
    }
}

/// Whether the day is past where its station is, as the application tells Cortex.
fn historical(scope: &Scope) -> &'static str {
    let zone = clock::zone(&scope.timezone).unwrap_or(jiff::tz::TimeZone::UTC);
    if scope.date < clock::today(&zone).to_string() {
        "true"
    } else {
        "false"
    }
}

/// One read of a day with one key.
struct Reading<'a> {
    traffic: Option<&'a super::Traffic>,
    http: &'a Http,
    origin: &'a str,
    key: &'a Key,
    scope: &'a Scope,
    referer: String,
    historical: &'static str,
    throttle: &'a Throttle,
    check: &'a Authority,
    /// The itineraries a read of some of the day's wants.
    wanted: Option<&'a Wanted<'a>>,
    /// When the read began, before anything it waited on.
    started_at: i64,
    /// What its responses come to.
    bytes: CaptureBudget,
}
impl Reading<'_> {
    /// What a list is asked for with: the day, and whether it is past.
    fn list_params(&self) -> [(&str, &str); 3] {
        [
            ("historicalDay", self.historical),
            ("localDate", self.scope.date.as_str()),
            ("serviceAreaId", self.scope.service_area_id.as_str()),
        ]
    }
    /// The day's two lists. Neither depends on the other: both are asked at once, and each is
    /// let finish, so a list waiting out a cooldown ends the read throttled even when the other
    /// failed another way, as the worse of their failures.
    async fn lists(&self) -> std::result::Result<Lists, Failure> {
        let params = self.list_params();
        let (summaries, route_summaries) = match readers::together(
            self.list(SUMMARIES, "itinerarySummaries", &params),
            self.list(
                ROUTE_SUMMARIES,
                "rmsRouteSummaries",
                &[params.as_slice(), &[("statsFromSummaries", "true")]].concat(),
            ),
        )
        .await
        {
            (Ok(summaries), Ok(route_summaries)) => (summaries, route_summaries),
            (Err(failure), Ok(_)) | (Ok(_), Err(failure)) => return Err(failure),
            (Err(first), Err(second)) => return Err(first.worse(second)),
        };
        Ok(Lists::of(
            self.scope,
            self.started_at,
            summaries,
            route_summaries,
        ))
    }
    /// The day whole: its lists, then every itinerary they name.
    async fn day(&self, mode: Mode) -> std::result::Result<Capture, Failure> {
        let lists = self.lists().await?;
        let listed = itineraries_listed(&lists.summaries, self.scope)?;
        let itineraries = self.itineraries(&listed).await?;
        Ok(Capture::of(mode, lists, itineraries))
    }
    /// The itineraries its reader wants of the day's list: none for a reader that wants the day.
    async fn some(&self) -> std::result::Result<Vec<ItineraryCapture>, Failure> {
        let summaries = self
            .list(SUMMARIES, "itinerarySummaries", &self.list_params())
            .await?;
        let listed = match self.wanted {
            Some(wanted) => wanted(&summaries)?,
            None => Vec::new(),
        };
        self.itineraries(&listed).await
    }
    /// `endpoint` with `params`, signed and downloaded as it came.
    async fn get(
        &self,
        endpoint: &str,
        params: &[(&str, &str)],
        limit: usize,
    ) -> std::result::Result<Wire, Failure> {
        let _admitted = self.throttle.admitted(self.check).await?;
        let (url, headers) = self.key.sign(self.origin, endpoint, params);
        super::traffic::measure(
            self.traffic,
            endpoint,
            0,
            self.throttle.download(self.http.wire(
                &url,
                "application/json",
                &headers,
                &self.referer,
                limit,
            )),
        )
        .await
        .map_err(|error| {
            let endpoint = match endpoint {
                SUMMARIES => SUMMARIES,
                ROUTE_SUMMARIES => ROUTE_SUMMARIES,
                _ if endpoint.starts_with(ITINERARY) => {
                    "/operations/execution/api/itineraries/{id}"
                }
                _ => "unknown",
            };
            self.throttle.refused(endpoint, error)
        })
    }
    /// `endpoint` posted as JSON, signed and downloaded as it came.
    async fn post_json(
        &self,
        endpoint: &'static str,
        body: String,
        limit: usize,
    ) -> std::result::Result<Wire, Failure> {
        let _admitted = self.throttle.admitted(self.check).await?;
        let (url, headers) = self.key.sign_method("POST", self.origin, endpoint, &[]);
        super::traffic::measure(
            self.traffic,
            endpoint,
            body.len(),
            self.throttle.download(
                self.http
                    .post_wire(&url, body, &headers, &self.referer, limit),
            ),
        )
        .await
        .map_err(|error| self.throttle.refused(endpoint, error))
    }
    /// A list, holding its `entries`, asked again while Cortex is briefly unavailable or
    /// redirects: a redirect that lasts sends the session to sign in.
    async fn list(
        &self,
        endpoint: &str,
        entries: &'static str,
        params: &[(&str, &str)],
    ) -> std::result::Result<Value, Failure> {
        let mut attempt = 1;
        loop {
            match self.get(endpoint, params, MAX_BODY).await {
                Ok(wire) => {
                    let read = move |text: String| Ok((text.len(), parsed(&text, entries)?));
                    let (bytes, list) = decoded(wire, MAX_BODY, read).await?;
                    self.bytes.add(bytes)?;
                    return Ok(list);
                }
                Err(failure) if passing(&failure) && attempt < LIST_ATTEMPTS => {
                    if !self.throttle.wait().await? {
                        tokio::time::sleep(RETRY_PAUSE * attempt).await;
                    }
                    (self.check)().await.map_err(Failure::Stopped)?;
                    attempt += 1;
                }
                Err(failure) => return Err(failure),
            }
        }
    }
    async fn itinerary_wire(&self, id: &str, limit: usize) -> std::result::Result<Wire, Failure> {
        let params = [
            ("documentType", "Itinerary"),
            ("historicalDay", self.historical),
            ("itineraryId", id),
            ("serviceAreaId", self.scope.service_area_id.as_str()),
        ];
        self.get(&itinerary_path(id), &params, limit).await
    }

    /// One itinerary's detail, when it is the one asked for, of the driver listed.
    async fn itinerary(
        &self,
        (id, transporter): &(String, String),
        limit: usize,
    ) -> std::result::Result<Compressed, Failure> {
        let wire = self.itinerary_wire(id, limit).await?;
        let (id, transporter) = (id.clone(), transporter.clone());
        let owner = |text: &str, id: &str, transporter: &str| {
            ensure(
                owned_by(text, id, transporter),
                "routes_scope_mismatch",
                502,
            )
            .map_err(Failure::from)
        };
        // Selected itineraries go to the meal reader, which checks its own evidence.
        if self.wanted.is_some() {
            return detail(wire, limit, Compressed::temporary, move |text| {
                owner(text, &id, &transporter)
            })
            .await;
        }
        detail(wire, limit, Compressed::of_text, move |text| {
            // Check the whole outline while the body is decoded and still pending. Only
            // on failure distinguish a wrong owner from a malformed response as before.
            if !Outline::for_archive(text, &id, &transporter) {
                owner(text, &id, &transporter)?;
                return Err(Failure::Invalid);
            }
            Ok(())
        })
        .await
    }
    /// Every itinerary `listed` names, a few at a time, then what failed once more. What
    /// Cortex throttled is asked again after each cooldown, fewer at a time, while the
    /// read's wait budget and `ROUNDS` last.
    async fn itineraries(
        &self,
        listed: &[(String, String)],
    ) -> std::result::Result<Vec<ItineraryCapture>, Failure> {
        let mut read: Vec<Option<Compressed>> = vec![None; listed.len()];
        let mut failure = None;
        let mut asked_again = false;
        for round in 0..ROUNDS {
            let pending: Vec<usize> = (0..listed.len()).filter(|i| read[*i].is_none()).collect();
            if pending.is_empty() {
                break;
            }
            if round > 0 {
                if !self.throttle.wait().await? {
                    if asked_again {
                        break;
                    }
                    asked_again = true;
                    tokio::time::sleep(RETRY_PAUSE).await;
                }
                (self.check)().await.map_err(Failure::Stopped)?;
            }
            failure = None;
            let mut answers = stream::iter(pending)
                .map(|index| async move {
                    let limit = MAX_BODY.min(self.bytes.remaining());
                    (index, self.itinerary(&listed[index], limit).await)
                })
                // The gate admits as many at once as the account may ask for. As many more
                // wait their place, so one is asked for as soon as a place is free, while the
                // answer that freed it is still being decoded and checked.
                .buffer_unordered(2 * self.throttle.gate.width());
            while let Some((index, answer)) = answers.next().await {
                match answer {
                    Ok(detail) => {
                        self.bytes.add(detail.bytes)?;
                        read[index] = Some(detail);
                    }
                    // Its authority gone, the read ends before another request is admitted
                    // in the one's place, which would not have waited and so not asked.
                    Err(stopped @ Failure::Stopped(_)) => return Err(stopped),
                    Err(missed) => {
                        failure = Some(match failure {
                            Some(earlier) => missed.worse(earlier),
                            None => missed,
                        })
                    }
                }
            }
        }
        read.into_iter()
            .zip(listed)
            .map(|(detail, (id, transporter))| {
                Some(ItineraryCapture {
                    id: id.clone(),
                    transporter_id: transporter.clone(),
                    detail: detail?,
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| {
                failure.unwrap_or_else(|| Error::new("routes_capture_invalid", 502).into())
            })
    }
}

/// Parses Cortex's `POST /operations/execution/api/tasks/trDetails` payload into tote bag,
/// deduplicated customer notes, and access codes per `trId`.
fn parse_task_details(text: String) -> Result<Vec<TaskDetail>> {
    let body = parsed(&text, "trDetails")?;
    let mut out = Vec::new();
    for item in body["trDetails"].as_array().into_iter().flatten() {
        let Some(tr_id) = item["trId"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let bag = item["bagName"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 64)
            .map(str::to_owned);
        let mut notes = Vec::new();
        let mut push_note = |raw: &str| {
            let s = raw.trim();
            if !s.is_empty()
                && s.len() <= 1024
                && !notes.iter().any(|existing: &String| existing == s)
            {
                notes.push(s.to_owned());
            }
        };
        if let Some(instructions) = item["instructions"].as_str() {
            push_note(instructions);
        }
        for note in item["packageNotes"].as_array().into_iter().flatten() {
            for content in note["noteContent"].as_array().into_iter().flatten() {
                if let Some(s) = content.as_str() {
                    push_note(s);
                }
            }
        }
        let access = &item["addressAccessibility"];
        if let Some(hint) = access["deliveryHint"].as_str() {
            push_note(hint);
        }
        let mut access_codes = Vec::new();
        for code in access["accessCode"].as_array().into_iter().flatten() {
            if let Some(s) = code.as_str().map(str::trim)
                && !s.is_empty()
                && s.len() <= 128
                && !access_codes.iter().any(|existing: &String| existing == s)
            {
                access_codes.push(s.to_owned());
            }
        }
        out.push(TaskDetail {
            task_type: item["taskType"].as_str().map(str::to_owned),
            tr_id: tr_id.to_owned(),
            bag,
            notes,
            access_codes,
        });
    }
    Ok(out)
}

#[cfg(test)]
#[path = "../../tests/backend/collections/routes/native.rs"]
mod tests;
