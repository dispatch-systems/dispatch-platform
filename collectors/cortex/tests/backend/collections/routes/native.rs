use super::*;
use crate::collections::routes::{
    Method,
    collect::{ReadContext, read_natively},
};
use crate::connection::{Driver, gate::tests::listen};
use crate::routes::{Collection, fixture};
use axum::{
    Router,
    body::Body,
    extract::{Request as Asked, State},
    http::{HeaderValue, Response, StatusCode, header},
};
use dispatch_core::collection::browser::{
    Driver as _,
    http::{Cookie, FIXTURE},
};
use dispatch_core::collection::metrics::Recorder;
use serde_json::json;
use std::{
    collections::HashMap,
    io::Write,
    os::unix::fs::PermissionsExt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use tokio::{sync::Notify, time::Instant};
fn authorized() -> dispatch_core::collection::browser::Pending<'static, ()> {
    Box::pin(async { Ok(()) })
}

const AREA: &str = "area-1";
const COMPANY: &str = "company-1";

fn request() -> Request {
    Request {
        collection: Collection::Routes,
        mode: Mode::Final,
        date: "2026-09-25".into(),
        station: "TST1".into(),
        timezone: "America/Los_Angeles".into(),
        dsp_name: "Fixture Logistics".into(),
        dsp_abbreviation: "FXTR".into(),
        service_area_id: Some(AREA.into()),
        provider: Some(COMPANY.into()),
    }
}

/// What the stand-in does besides answering as Cortex does.
#[derive(Clone, Copy, Debug)]
enum Plays {
    /// The second itinerary fails once.
    FlakyItinerary,
    /// Every read signed with the first key the page handed out is refused.
    RefusesFirstKey,
    RefusesEveryKey,
    /// The first read redirects to sign-in, as Cortex did once for a whole poll.
    RedirectsOnce,
    /// Every read redirects to sign-in, and so does the page after its first load.
    SignsOut,
    /// The console's page, without a key.
    NoKey,
    /// A sign-in page served in the console's place.
    SignInPage,
    /// The list answered is not one.
    MalformedList,
    /// The reader's scope is for another station than the job requested.
    WrongStation,
    /// The second itinerary never answers.
    ItineraryDown,
    /// The second itinerary is answered with the first's.
    WrongItinerary,
    /// The second itinerary is its driver's, but its stops are malformed.
    MalformedItinerary {
        persistent: bool,
    },
    /// Matching IDs in a positional array, which the archive cannot read as a detail object.
    PositionalItinerary,
    /// A scope value deeper than the archive reader accepts.
    NestedDate,
    /// The archive decoder interprets this first key as embedded JSON.
    InvalidEmbeddedDate {
        padded: bool,
    },
    /// One itinerary asks for a cooldown once, then answers normally.
    ThrottledOnce,
    /// That itinerary remains throttled after retrying.
    Throttled,
    /// That itinerary is throttled the first two times it is asked for, then answers.
    ThrottledTwice,
    /// That itinerary asks once for a cooldown longer than a read waits, then answers.
    ThrottledLong,
    /// Each list asks once for a cooldown over half of what a read waits, then answers.
    ListsThrottled,
    /// The route summaries ask for a cooldown each time; the summaries, answering a moment
    /// later, while that cooldown runs, are not found.
    OneListThrottled,
    /// The list's page hands out another session's cookie, and only it signs in from then on.
    RenewsTheSession,
    /// The summaries fail with this, and the route summaries, answered once they have, ask for a
    /// person.
    AsksForAPerson(StatusCode),
}

/// Cortex for one session: its list page hands out a key, and every read must be signed
/// with one as Cortex checks it, carry the session's cookie and ask for gzip.
struct Stand {
    plays: Plays,
    day: Capture,
    /// Each key the page handed out, by the session it names, in order.
    keys: Mutex<Vec<(String, String)>>,
    pages: AtomicUsize,
    reads: AtomicUsize,
    /// How many times each itinerary was asked for, and each list where it counts them.
    asked: Mutex<HashMap<String, usize>>,
    /// The stand-in rejects a retry before the delay it told the reader has passed.
    throttled_until: Mutex<Option<Instant>>,
    /// Told once the summaries have failed, for the route summaries that wait for it.
    failed: Notify,
    /// Itineraries being answered now, and the most there were at once.
    answering: AtomicUsize,
    most_at_once: AtomicUsize,
}
impl Stand {
    fn signed(&self, path: &str, query: &str, request: &Asked) -> Option<usize> {
        let header = |name: &str| {
            request
                .headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
        };
        let (session, stamp) = (header("x-cortex-session"), header("x-cortex-timestamp"));
        let keys = self.keys.lock().unwrap();
        let key = keys.iter().position(|(s, _)| s == session)?;
        let mut pairs: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        pairs.sort();
        let sorted = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish();
        let canonical = [
            "GET",
            path,
            &sorted,
            &format!("x-cortex-session:{session}"),
            &format!("x-cortex-timestamp:{stamp}"),
            "",
            "x-cortex-session;x-cortex-timestamp",
        ]
        .join("\n");
        let mut mac =
            <Hmac<sha2::Sha256> as KeyInit>::new_from_slice(keys[key].1.as_bytes()).unwrap();
        mac.update(canonical.as_bytes());
        let fresh = stamp
            .parse::<i64>()
            .is_ok_and(|t| (now() - t).abs() < 15 * 60 * 1000);
        (fresh
            && header("user-ref") == "cortex-webapp-user"
            && STANDARD.encode(mac.finalize().into_bytes()) == header("x-cortex-hmac-signature"))
        .then_some(key)
    }
    fn page(&self) -> Response<Body> {
        let loads = self.pages.fetch_add(1, Ordering::SeqCst) + 1;
        let html = |title: &str, body: String| {
            Response::builder()
                .header(header::CONTENT_TYPE, "text/html;charset=UTF-8")
                .body(Body::from(format!(
                    "<html><head><title>{title}</title></head><body>{body}</body></html>"
                )))
                .unwrap()
        };
        match self.plays {
            Plays::SignsOut if loads > 1 => redirect(),
            Plays::NoKey => html("DSP Console", "<div id=\"root\"></div>".into()),
            Plays::SignInPage => html("Amazon Sign-In", "<form></form>".into()),
            _ => {
                let (session, secret) =
                    (format!("session-{loads}"), format!("fixture-key-{loads}"));
                self.keys
                    .lock()
                    .unwrap()
                    .push((session.clone(), secret.clone()));
                let state =
                    json!({"hmacSession":{"sessionKey":secret,"sessionId":session,"enabled":true}});
                html(
                    "DSP Console",
                    format!(
                        "<script type=\"a-state\" data-a-state=\"{{&quot;key&quot;:&quot;hmacSession&quot;}}\">{state}</script>"
                    ),
                )
            }
        }
    }
    fn read(&self, path: &str, query: &str, request: &Asked) -> Response<Body> {
        let first = self.reads.fetch_add(1, Ordering::SeqCst) == 0;
        if matches!(self.plays, Plays::SignsOut)
            || matches!(self.plays, Plays::RedirectsOnce) && first
        {
            return redirect();
        }
        let Some(key) = self.signed(path, query, request) else {
            return status(StatusCode::FORBIDDEN);
        };
        if matches!(self.plays, Plays::RefusesEveryKey)
            || matches!(self.plays, Plays::RefusesFirstKey) && key == 0
        {
            return status(StatusCode::FORBIDDEN);
        }
        let gzip = request
            .headers()
            .get(header::ACCEPT_ENCODING)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.contains("gzip"));
        if !gzip {
            return status(StatusCode::NOT_ACCEPTABLE);
        }
        let query: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
            .into_owned()
            .collect();
        let asks = |wanted: &[(&str, &str)]| {
            query.len() == wanted.len()
                && wanted
                    .iter()
                    .all(|(n, v)| query.get(*n).is_some_and(|q| q == v))
        };
        let day = [
            ("historicalDay", "true"),
            ("localDate", "2026-09-25"),
            ("serviceAreaId", AREA),
        ];
        if let Some(list @ ("summaries" | "route-summaries")) =
            path.strip_prefix("/operations/execution/api/")
            && matches!(self.plays, Plays::OneListThrottled)
        {
            self.ask(list);
            return match list {
                "route-summaries" => Response::builder()
                    .status(StatusCode::TOO_MANY_REQUESTS)
                    .header(header::RETRY_AFTER, "70")
                    .body(Body::empty())
                    .unwrap(),
                _ => status(StatusCode::NOT_FOUND),
            };
        }
        if let Some(list @ ("summaries" | "route-summaries")) =
            path.strip_prefix("/operations/execution/api/")
            && let Plays::AsksForAPerson(failed) = self.plays
        {
            self.ask(list);
            if list == "route-summaries" {
                return status(StatusCode::PRECONDITION_REQUIRED);
            }
            self.failed.notify_one();
            // A cooldown longer than a read waits, where it is one.
            return Response::builder()
                .status(failed)
                .header(header::RETRY_AFTER, "180")
                .body(Body::empty())
                .unwrap();
        }
        if let Some(list @ ("summaries" | "route-summaries")) =
            path.strip_prefix("/operations/execution/api/")
            && matches!(self.plays, Plays::ListsThrottled)
            && self.ask(list) == 1
        {
            return Response::builder()
                .status(StatusCode::TOO_MANY_REQUESTS)
                .header(header::RETRY_AFTER, "70")
                .body(Body::empty())
                .unwrap();
        }
        let body = match path.strip_prefix("/operations/execution/api/") {
            Some("summaries") if asks(&day) => match self.plays {
                Plays::MalformedList => "[]".into(),
                _ => self.day.lists.summaries.to_string(),
            },
            Some("route-summaries")
                if asks(&[day.as_slice(), &[("statsFromSummaries", "true")]].concat()) =>
            {
                self.day.lists.route_summaries.to_string()
            }
            Some(route) => {
                let Some(id) = route.strip_prefix("itineraries/") else {
                    return status(StatusCode::NOT_FOUND);
                };
                let wanted = [
                    ("documentType", "Itinerary"),
                    ("historicalDay", "true"),
                    ("itineraryId", id),
                    ("serviceAreaId", AREA),
                ];
                let Some(index) = self.day.itineraries.iter().position(|i| i.id == id) else {
                    return status(StatusCode::NOT_FOUND);
                };
                if !asks(&wanted) {
                    return status(StatusCode::BAD_REQUEST);
                }
                let times = self.ask(id);
                match self.plays {
                    Plays::ThrottledOnce if index == 1 && times == 1 => {
                        *self.throttled_until.lock().unwrap() =
                            Some(Instant::now() + Duration::from_secs(20));
                        return Response::builder()
                            .status(StatusCode::TOO_MANY_REQUESTS)
                            .header(header::RETRY_AFTER, "20")
                            .body(Body::empty())
                            .unwrap();
                    }
                    Plays::ThrottledOnce
                        if index == 1
                            && self
                                .throttled_until
                                .lock()
                                .unwrap()
                                .is_some_and(|until| until > Instant::now()) =>
                    {
                        return status(StatusCode::TOO_MANY_REQUESTS);
                    }
                    Plays::ThrottledLong if index == 1 && times == 1 => {
                        return Response::builder()
                            .status(StatusCode::TOO_MANY_REQUESTS)
                            .header(header::RETRY_AFTER, "180")
                            .body(Body::empty())
                            .unwrap();
                    }
                    Plays::ThrottledTwice if index == 1 && times > 2 => {
                        self.day.itineraries[index].detail.text().unwrap()
                    }
                    Plays::Throttled | Plays::ThrottledTwice if index == 1 => {
                        return Response::builder()
                            .status(StatusCode::TOO_MANY_REQUESTS)
                            .header(header::RETRY_AFTER, "0")
                            .body(Body::empty())
                            .unwrap();
                    }
                    Plays::FlakyItinerary if index == 1 && times == 1 => {
                        return status(StatusCode::SERVICE_UNAVAILABLE);
                    }
                    Plays::ItineraryDown if index == 1 => {
                        return status(StatusCode::SERVICE_UNAVAILABLE);
                    }
                    Plays::WrongItinerary if index == 1 => {
                        self.day.itineraries[0].detail.text().unwrap()
                    }
                    Plays::InvalidEmbeddedDate { padded } if index == 1 && times == 1 => {
                        let raw = if padded { json!("0 ") } else { json!(0) };
                        json!({
                            "itineraryDetails": {"itineraryId":id,"transporterId":"driver-2",
                            "localDate":{"$serde_json::private::RawValue":raw},"stops":[]}
                        })
                        .to_string()
                    }
                    Plays::NestedDate if index == 1 && times == 1 => {
                        let nested = format!("{}0{}", "[".repeat(130), "]".repeat(130));
                        format!(
                            r#"{{"itineraryDetails":{{"itineraryId":"{id}","transporterId":"driver-2","localDate":{nested},"stops":[]}}}}"#
                        )
                    }
                    Plays::PositionalItinerary if index == 1 && times == 1 => json!({
                        "itineraryDetails": [id, "driver-2", COMPANY, AREA, "2026-09-25", []]
                    })
                    .to_string(),
                    Plays::MalformedItinerary { persistent }
                        if index == 1 && (persistent || times == 1) =>
                    {
                        let mut detail: Value =
                            serde_json::from_str(&self.day.itineraries[1].detail.text().unwrap())
                                .unwrap();
                        detail["itineraryDetails"]["stops"] = json!("none");
                        detail.to_string()
                    }
                    _ => self.day.itineraries[index].detail.text().unwrap(),
                }
            }
            None => return status(StatusCode::NOT_FOUND),
        };
        let mut gzipped = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gzipped.write_all(body.as_bytes()).unwrap();
        Response::builder()
            .header(header::CONTENT_TYPE, "application/json;charset=UTF-8")
            .header(header::CONTENT_ENCODING, "gzip")
            .body(Body::from(gzipped.finish().unwrap()))
            .unwrap()
    }
    /// How many times `name`, an itinerary or a list, has been asked for, this one counted.
    fn ask(&self, name: &str) -> usize {
        let mut asked = self.asked.lock().unwrap();
        let times = asked.entry(name.to_owned()).or_default();
        *times += 1;
        *times
    }
    fn asked(&self, id: &str) -> usize {
        self.asked.lock().unwrap().get(id).copied().unwrap_or(0)
    }
}
fn status(code: StatusCode) -> Response<Body> {
    Response::builder()
        .status(code)
        .body(Body::empty())
        .unwrap()
}
fn redirect() -> Response<Body> {
    Response::builder()
        .status(StatusCode::FOUND)
        .header(header::LOCATION, "/ap/signin")
        .body(Body::empty())
        .unwrap()
}
async fn answer(State(stand): State<Arc<Stand>>, request: Asked) -> Response<Body> {
    let renews = matches!(stand.plays, Plays::RenewsTheSession);
    let session = if renews && stand.pages.load(Ordering::SeqCst) > 0 {
        "session-token=renewed"
    } else {
        "session-token=fixture"
    };
    let signed_in = request
        .headers()
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split("; ").any(|c| c == session));
    if !signed_in {
        return redirect();
    }
    let (path, query) = (
        request.uri().path().to_owned(),
        request.uri().query().unwrap_or("").to_owned(),
    );
    if path == "/operations/execution/itineraries" {
        let mut page = stand.page();
        if renews {
            let renewed = HeaderValue::from_static("session-token=renewed; Path=/");
            page.headers_mut().insert(header::SET_COOKIE, renewed);
        }
        return page;
    }
    // An itinerary takes a moment of the test's clock, so those asked for together overlap.
    // The summaries answer once the route summaries' cooldown has begun, and the route summaries
    // that ask for a person once the summaries have failed.
    if matches!(stand.plays, Plays::OneListThrottled) && path.ends_with("/api/summaries") {
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    if matches!(stand.plays, Plays::AsksForAPerson(_)) && path.ends_with("/api/route-summaries") {
        stand.failed.notified().await;
    }
    let held = matches!(stand.plays, Plays::ThrottledTwice) && path.contains("/itineraries/");
    if held {
        let answering = stand.answering.fetch_add(1, Ordering::SeqCst) + 1;
        stand.most_at_once.fetch_max(answering, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    let answer = stand.read(&path, &query, &request);
    if held {
        stand.answering.fetch_sub(1, Ordering::SeqCst);
    }
    answer
}

/// A stand-in playing `plays`, and the session a browser signed in to it with.
async fn stand_in(plays: Plays) -> (Arc<Stand>, SignedIn) {
    let (listener, origin) = listen().await;
    let mut day = fixture(&request()).unwrap();
    if matches!(plays, Plays::WrongStation) {
        day.lists.scope.station = "TST2".into();
    }
    let stand = Arc::new(Stand {
        plays,
        day,
        keys: Mutex::default(),
        pages: AtomicUsize::new(0),
        reads: AtomicUsize::new(0),
        asked: Mutex::default(),
        throttled_until: Mutex::default(),
        failed: Notify::new(),
        answering: AtomicUsize::new(0),
        most_at_once: AtomicUsize::new(0),
    });
    let app = Router::new().fallback(answer).with_state(stand.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let session = SignedIn {
        origin,
        cookies: vec![Cookie {
            name: "session-token".into(),
            value: "fixture".into(),
            domain: FIXTURE.into(),
            path: "/".into(),
            secure: false,
            expires: None,
        }],
        user_agent: "Fixture".into(),
    };
    (stand, session)
}

#[tokio::test]
async fn a_day_is_read_whole_with_the_key_its_list_page_carries() {
    let (stand, session) = stand_in(Plays::FlakyItinerary).await;
    let mut native = Native::new(&session).unwrap();
    let scope = stand.day.lists.scope.clone();
    let capture = native.read(&scope, Mode::Final, &authorized).await.unwrap();
    capture.validate(&request()).unwrap();
    assert_eq!(capture.lists.summaries, stand.day.lists.summaries);
    assert_eq!(
        capture.lists.route_summaries,
        stand.day.lists.route_summaries
    );
    let read = |capture: &Capture| {
        capture
            .itineraries
            .iter()
            .map(|i| {
                (
                    i.id.clone(),
                    i.transporter_id.clone(),
                    i.detail.text().unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(read(&capture), read(&stand.day));
    // The itinerary that failed was asked for once more.
    assert_eq!(stand.asked("itinerary-2"), 2);
    // The key is kept for the next read.
    native.read(&scope, Mode::Final, &authorized).await.unwrap();
    assert_eq!(stand.pages.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_day_not_read_whole_says_why() {
    let cases = [
        // A refused key is asked of the page again once; a redirect for a moment is asked
        // again.
        (Plays::RefusesFirstKey, "read", 2),
        (Plays::RedirectsOnce, "read", 1),
        (Plays::RefusesEveryKey, "routes_native_refused", 2),
        // A redirect that lasts has the page asked again, which sends the session to sign in.
        (Plays::SignsOut, "routes_native_signed_out", 2),
        (Plays::NoKey, "routes_native_no_key", 1),
        (Plays::SignInPage, "routes_native_signed_out", 1),
        // Never a day of no itineraries from a list that is not one.
        (Plays::MalformedList, "cortex_content_incomplete", 1),
        (Plays::ItineraryDown, "provider_unavailable", 1),
        (Plays::WrongItinerary, "routes_scope_mismatch", 1),
        // Whatever else it met: nothing more is asked of Cortex.
        (
            Plays::AsksForAPerson(StatusCode::TOO_MANY_REQUESTS),
            "captcha_required",
            1,
        ),
    ];
    let outcomes = futures_util::future::join_all(cases.map(|(plays, _, _)| async move {
        let (stand, session) = stand_in(plays).await;
        let outcome = match Native::new(&session)
            .unwrap()
            .read(&stand.day.lists.scope, Mode::Final, &authorized)
            .await
        {
            Ok(capture) => {
                capture.validate(&request()).unwrap();
                "read".to_owned()
            }
            Err(Failure::Unavailable(error) | Failure::Stopped(error)) => error.code,
            Err(failure) => failure.label().to_owned(),
        };
        (plays, outcome, stand.pages.load(Ordering::SeqCst))
    }))
    .await;
    for ((plays, outcome, pages), (_, expected, expected_pages)) in outcomes.into_iter().zip(cases)
    {
        assert_eq!(
            (outcome.as_str(), pages),
            (expected, expected_pages),
            "{plays:?}"
        );
    }
}

// Cortex briefly unavailable for one list, which would be asked again, asks for a person at the
// other: the read ends then.
#[tokio::test]
async fn once_one_list_asks_for_a_person_the_other_is_not_asked_again() {
    let (stand, session) = stand_in(Plays::AsksForAPerson(StatusCode::SERVICE_UNAVAILABLE)).await;
    let mut native = Native::new(&session).unwrap();
    let read = native
        .read(&stand.day.lists.scope, Mode::Final, &authorized)
        .await;
    let Err(Failure::Stopped(error)) = read else {
        panic!("the read went on")
    };
    assert_eq!(error.code, "captcha_required");
    assert_eq!(
        (stand.asked("summaries"), stand.asked("route-summaries")),
        (1, 1)
    );
}

#[tokio::test]
async fn a_days_lists_are_read_alone_and_checked_against_what_was_asked() {
    let (stand, session) = stand_in(Plays::FlakyItinerary).await;
    let scope = stand.day.lists.scope.clone();
    let mut native = Native::new(&session).unwrap();
    let mut read = async |request: Request| native.read_lists(&scope, &request, &authorized).await;
    let lists = read(request()).await.unwrap();
    assert_eq!(lists.scope, scope);
    assert_eq!(lists.summaries, stand.day.lists.summaries);
    assert_eq!(lists.route_summaries, stand.day.lists.route_summaries);
    // Lists of another station's day are not the day's.
    let another = Request {
        station: "TST2".into(),
        ..request()
    };
    assert!(matches!(read(another).await, Err(Failure::Invalid)));
    // The two reads asked for the page's key once, each list twice and no itinerary.
    assert_eq!(stand.pages.load(Ordering::SeqCst), 1);
    assert_eq!(stand.reads.load(Ordering::SeqCst), 4);
    assert_eq!(
        (stand.asked("itinerary-1"), stand.asked("itinerary-2")),
        (0, 0)
    );
}

async fn unprompted(_: i64, _: String) -> Result<()> {
    Ok(())
}
/// What a job that reads `stand`'s day natively has of it, and what its metrics say: how it
/// was read, and why it must be read another way.
async fn job_reads(
    (stand, session): &(Arc<Stand>, SignedIn),
) -> (Result<Option<Capture>>, Option<String>, Option<String>) {
    let metrics = Recorder::new(&json!({}));
    let read = read_natively(
        Native::new(session).unwrap(),
        &request(),
        &stand.day.lists.scope,
        &ReadContext {
            metrics: &metrics,
            check: &authorized,
        },
        &unprompted,
    )
    .await;
    let metrics = metrics.snapshot();
    (read, metrics.method, metrics.fallback)
}

#[tokio::test]
async fn a_day_a_job_reads_natively_is_kept_once_checked() {
    for plays in [
        Plays::FlakyItinerary,
        Plays::MalformedItinerary { persistent: false },
        Plays::PositionalItinerary,
        Plays::NestedDate,
        Plays::InvalidEmbeddedDate { padded: false },
        Plays::InvalidEmbeddedDate { padded: true },
    ] {
        let site = stand_in(plays).await;
        let (day, method, fallback) = job_reads(&site).await;
        assert_eq!(
            (method.as_deref(), fallback),
            (Some("routes_native"), None),
            "{plays:?}"
        );
        let day = day.unwrap().unwrap();
        day.validate(&request()).unwrap();
        let stand = site.0;
        // Two lists, both itineraries and only the failed itinerary a second time.
        assert_eq!(stand.reads.load(Ordering::SeqCst), 5);
        assert_eq!(stand.asked("itinerary-1"), 1);
        assert_eq!(stand.asked("itinerary-2"), 2);
        assert_eq!(
            day.itineraries[1].detail.text().unwrap(),
            stand.day.itineraries[1].detail.text().unwrap()
        );
    }
    // Otherwise its metrics say why: as the reader names it, or a day read whole that fails the
    // checks.
    for (plays, why) in [
        (Plays::NoKey, "routes_native_no_key"),
        (Plays::WrongStation, "routes_native_invalid"),
        (
            Plays::MalformedItinerary { persistent: true },
            "routes_native_invalid",
        ),
    ] {
        let site = stand_in(plays).await;
        let (day, method, fallback) = job_reads(&site).await;
        assert!(day.unwrap().is_none(), "{plays:?}");
        if matches!(plays, Plays::MalformedItinerary { .. }) {
            assert_eq!(site.0.asked("itinerary-1"), 1);
            assert_eq!(site.0.asked("itinerary-2"), 2);
        }
        assert_eq!(
            (method, fallback.as_deref()),
            (None, Some(why)),
            "{plays:?}"
        );
    }
}

#[tokio::test]
async fn a_selected_itinerary_leaves_the_evidence_check_to_the_meal_reader() {
    let (stand, session) = stand_in(Plays::MalformedItinerary { persistent: true }).await;
    let scope = &stand.day.lists.scope;
    let selected = |_: &Value| Ok(vec![("itinerary-2".to_owned(), "driver-2".to_owned())]);
    let read = Native::new(&session)
        .unwrap()
        .read_some(scope, &authorized, &selected)
        .await
        .unwrap();
    assert_eq!(stand.asked("itinerary-2"), 1);
    let body: Value = serde_json::from_str(&read[0].detail.text().unwrap()).unwrap();
    assert_eq!(body["itineraryDetails"]["stops"], "none");
}

// The next read of the job, and the job after it, sign in with the cookie Cortex set last.
#[tokio::test]
async fn a_job_with_no_browser_keeps_the_session_its_day_renewed() {
    let (_stand, session) = stand_in(Plays::RenewsTheSession).await;
    let root = tempfile::tempdir().unwrap();
    std::fs::set_permissions(root.path(), PermissionsExt::from_mode(0o700)).unwrap();
    let profile = root.path().join("cortex-browseros");
    let mut driver = Driver::resumed(&session, &profile, Some(&session.origin)).unwrap();
    let metrics = Recorder::new(&json!({}));
    for _ in 0..2 {
        let day = driver
            .collect_routes_with(
                &request(),
                &Method::default(),
                &metrics,
                unprompted,
                &authorized,
            )
            .await
            .unwrap();
        day.validate(&request()).unwrap();
    }
    let kept = driver.session().await.unwrap().unwrap();
    let cookies: Vec<&str> = kept.cookies.iter().map(|c| c.value.as_str()).collect();
    assert_eq!(cookies, ["renewed"]);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_throttled_itinerary_is_retried_without_reading_successful_ones_again() {
    let (stand, session) = stand_in(Plays::ThrottledOnce).await;
    let mut reader = Native::new(&session).unwrap();
    let capture = reader
        .read(&stand.day.lists.scope, Mode::Final, &authorized)
        .await
        .unwrap();
    capture.validate(&request()).unwrap();
    assert_eq!(stand.asked("itinerary-1"), 1);
    assert_eq!(stand.asked("itinerary-2"), 2);
    assert_eq!(stand.pages.load(Ordering::SeqCst), 1);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_cooldown_both_lists_meet_at_once_is_waited_out_once() {
    let (stand, session) = stand_in(Plays::ListsThrottled).await;
    let mut reader = Native::new(&session).unwrap();
    // The two waits together are over what a read waits, the one cooldown well within it.
    let capture = reader
        .read(&stand.day.lists.scope, Mode::Final, &authorized)
        .await
        .unwrap();
    capture.validate(&request()).unwrap();
    // Each list was asked for once more after the cooldown, and nothing else again.
    assert_eq!(
        (stand.asked("summaries"), stand.asked("route-summaries")),
        (2, 2)
    );
    assert_eq!(stand.asked("itinerary-1"), 1);
    assert_eq!(reader.counts(), [("throttled", 2), ("downloads", 2)]);
}

// A list unavailable beside one waiting out a cooldown ends the read throttled, not with a
// fallback that would read the day with a page while the account cools.
#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_list_failing_beside_a_throttled_one_does_not_request_a_browser_fallback() {
    let site = stand_in(Plays::OneListThrottled).await;
    let (result, _, _) = job_reads(&site).await;
    let (stand, _) = site;
    assert_eq!(
        result.err().map(|error| error.code).as_deref(),
        Some("cortex_throttled")
    );
    // The throttled list was asked again after its cooldown, not left behind by the other's
    // failure.
    assert_eq!(
        (stand.asked("summaries"), stand.asked("route-summaries")),
        (1, 2)
    );
    assert_eq!(stand.asked("itinerary-1"), 0);
    assert_eq!(stand.pages.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn persistent_throttling_does_not_request_a_browser_fallback() {
    let site = stand_in(Plays::Throttled).await;
    let (result, _, _) = job_reads(&site).await;
    let (stand, _) = site;
    assert_eq!(
        result.err().map(|error| error.code).as_deref(),
        Some("cortex_throttled")
    );
    assert_eq!(stand.asked("itinerary-1"), 1);
    // It is asked for round after round, and the read ends once they are spent.
    assert_eq!(stand.asked("itinerary-2"), 12);
    assert_eq!(stand.pages.load(Ordering::SeqCst), 1);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_day_throttled_round_after_round_is_read_whole_fewer_at_a_time_until_reads_run_clean() {
    let (stand, session) = stand_in(Plays::ThrottledTwice).await;
    let mut reader = Native::new(&session).unwrap();
    let scope = stand.day.lists.scope.clone();
    let capture = reader.read(&scope, Mode::Final, &authorized).await.unwrap();
    capture.validate(&request()).unwrap();
    // What was read is kept through each round; only the throttled itinerary is asked again.
    assert_eq!(stand.asked("itinerary-1"), 1);
    assert_eq!(stand.asked("itinerary-2"), 3);
    // Each throttled round narrowed the next, and the read's record says so.
    assert_eq!(reader.counts(), [("throttled", 2), ("downloads", 1)]);
    // Another reader of the account, as a job's beside a live read's, is admitted as narrowly.
    stand.most_at_once.store(0, Ordering::SeqCst);
    let mut other = Native::new(&session).unwrap();
    other.read(&scope, Mode::Final, &authorized).await.unwrap();
    assert_eq!(other.counts(), [("downloads", 1)]);
    assert_eq!(stand.most_at_once.load(Ordering::SeqCst), 1);
    // Reads that go on meeting no throttle widen it again, a step at a time.
    reader.read(&scope, Mode::Final, &authorized).await.unwrap();
    assert_eq!(reader.counts(), [("downloads", 1)]);
    reader.read(&scope, Mode::Final, &authorized).await.unwrap();
    assert_eq!(reader.counts(), [("downloads", 2)]);
}

// A live read asks for the lists alone, with no round of itineraries after them.
#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_throttle_the_lists_alone_meet_narrows_the_gate_until_reads_run_clean() {
    let (stand, session) = stand_in(Plays::ListsThrottled).await;
    let mut reader = Native::new(&session).unwrap();
    let mut counts = Vec::new();
    for _ in 0..4 {
        reader
            .read_lists(&stand.day.lists.scope, &request(), &authorized)
            .await
            .unwrap();
        counts.push(reader.counts());
    }
    assert_eq!(
        counts,
        [
            vec![("throttled", 2), ("downloads", 2)],
            vec![("downloads", 2)],
            vec![("downloads", 2)],
            vec![]
        ]
    );
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_read_ended_by_a_long_cooldown_narrows_the_read_after_it() {
    let (stand, session) = stand_in(Plays::ThrottledLong).await;
    let mut reader = Native::new(&session).unwrap();
    let ended = reader
        .read(&stand.day.lists.scope, Mode::Final, &authorized)
        .await;
    assert!(matches!(ended, Err(Failure::Throttled(_))));
    tokio::time::advance(Duration::from_secs(180)).await;
    reader
        .read(&stand.day.lists.scope, Mode::Final, &authorized)
        .await
        .unwrap();
    assert_eq!(reader.counts(), [("downloads", 2)]);
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn authority_is_rechecked_after_cooldown_before_another_provider_request() {
    let (stand, session) = stand_in(Plays::ThrottledOnce).await;
    let mut native = Native::new(&session).unwrap();
    // The read's authority goes as Cortex throttles it.
    let check = {
        let stand = stand.clone();
        move || -> dispatch_core::collection::browser::Pending<'static, ()> {
            let current = stand.throttled_until.lock().unwrap().is_none();
            Box::pin(async move { dispatch_core::ensure(current, "connection_changed", 409) })
        }
    };
    let result = native
        .read(&stand.day.lists.scope, Mode::Final, &check)
        .await;
    assert!(
        matches!(result, Err(Failure::Stopped(error)) if error.is(dispatch_core::Code::ConnectionChanged))
    );
    // Each itinerary was asked for once, and the throttled one not again after the cooldown.
    assert_eq!(stand.asked("itinerary-1"), 1);
    assert_eq!(stand.asked("itinerary-2"), 1);
}

#[tokio::test]
async fn a_request_that_waited_at_the_gate_asks_its_authority_again_before_it_is_sent() {
    let (stand, session) = stand_in(Plays::FlakyItinerary).await;
    let scope = stand.day.lists.scope.clone();
    // Another reader of the account holds every place its gate has.
    let gate = crate::connection::gate::of(&session.origin, &scope.provider);
    let mut held = Vec::new();
    for _ in 0..gate.width() {
        held.push(gate.admit().await);
    }
    // The read's authority goes while its first request waits for a place.
    let checks = Arc::new(AtomicUsize::new(0));
    let check = {
        let checks = checks.clone();
        move || -> dispatch_core::collection::browser::Pending<'static, ()> {
            let current = checks.fetch_add(1, Ordering::SeqCst) == 0;
            Box::pin(async move { dispatch_core::ensure(current, "connection_changed", 409) })
        }
    };
    let mut native = Native::new(&session).unwrap();
    let read = native.read(&scope, Mode::Final, &check);
    tokio::pin!(read);
    tokio::select! {
        biased;
        _ = &mut read => panic!("the read was admitted while every place was held"),
        _ = std::future::ready(()) => {}
    }
    drop(held);
    assert!(
        matches!(read.await, Err(Failure::Stopped(error)) if error.is(dispatch_core::Code::ConnectionChanged))
    );
    // Nothing was asked of Cortex once it had gone, not even the list's page for its key.
    assert_eq!(checks.load(Ordering::SeqCst), 2);
    assert_eq!(stand.pages.load(Ordering::SeqCst), 0);
    assert_eq!(stand.asked("itinerary-1"), 0);
}

#[tokio::test]
async fn a_read_of_some_itineraries_asks_its_authority_again_before_each_request() {
    // The read's authority goes once Cortex has answered with the list's page, the list, or
    // the first itinerary: nothing more is asked of it after any. The account's gate admits
    // one request at a time here, so the second itinerary would follow the first.
    /// Whether the read's authority has gone, as the stand-in has answered so far.
    type Gone = fn(&Stand) -> bool;
    let cases: [(Gone, usize, usize, usize); 3] = [
        (|stand| stand.pages.load(Ordering::SeqCst) > 0, 1, 0, 0),
        (|stand| stand.reads.load(Ordering::SeqCst) > 0, 1, 1, 0),
        (|stand| stand.asked("itinerary-1") > 0, 1, 2, 1),
    ];
    for (index, (gone, pages, reads, first)) in cases.into_iter().enumerate() {
        let (stand, session) = stand_in(Plays::FlakyItinerary).await;
        let gate = crate::connection::gate::of(&session.origin, &stand.day.lists.scope.provider);
        for _ in 0..2 {
            gate.throttled(Duration::ZERO);
            gate.cooled(gate.cooldown().unwrap());
        }
        let check = {
            let stand = stand.clone();
            move || -> dispatch_core::collection::browser::Pending<'static, ()> {
                let current = !gone(&stand);
                Box::pin(async move { dispatch_core::ensure(current, "connection_changed", 409) })
            }
        };
        let every =
            |summaries: &Value| Ok(crate::routes::listed(summaries, &stand.day.lists.scope));
        let read = Native::new(&session)
            .unwrap()
            .read_some(&stand.day.lists.scope, &check, &every)
            .await;
        assert!(matches!(read, Err(Failure::Stopped(_))), "{index}");
        assert_eq!(stand.pages.load(Ordering::SeqCst), pages, "{index}");
        assert_eq!(stand.reads.load(Ordering::SeqCst), reads, "{index}");
        assert_eq!(stand.asked("itinerary-1"), first, "{index}");
        assert_eq!(stand.asked("itinerary-2"), 0, "{index}");
    }
}
