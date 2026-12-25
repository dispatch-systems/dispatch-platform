use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

const ORIGIN: &str = "https://logistics.amazon.com";

fn scope() -> Scope {
    Scope {
        date: "2026-10-18".into(),
        station: "TST1".into(),
        service_area_id: "area-1".into(),
        provider: "company-1".into(),
        timezone: "America/Los_Angeles".into(),
    }
}
fn request(url: &str) -> Value {
    json!({"method":"GET","url":format!("{ORIGIN}{url}"),"headers":{
        "Accept":"application/json, text/plain, */*","Cookie":"session-id=secret",
        "Authorization":"Bearer secret","X-Cortex-Hmac-Signature":"c2lnbmF0dXJl",
        "X-Cortex-Timestamp":"1760800000000","X-Cortex-Session":"session-1",
        "user-ref":"cortex-webapp-user"}})
}
const FIRST: &str = concat!(
    "/operations/execution/api/itineraries/it-1",
    "?documentType=Itinerary&historicalDay=true&itineraryId=it-1&serviceAreaId=area-1"
);

#[test]
fn a_paused_request_is_used_only_as_the_read_asked_for_with_only_its_signature() {
    let scope = scope();
    let listed = [
        ("it-1".to_owned(), "t-1".to_owned()),
        ("it:2".to_owned(), "t-2".to_owned()),
    ];
    let day = Day::new(&scope, &listed);
    let (read, signed) = day.signed(ORIGIN, &request(FIRST)).unwrap();
    assert_eq!(read, Read::Itinerary(0));
    assert_eq!(signed.url, format!("{ORIGIN}{FIRST}"));
    // Never the page's cookies, credentials or anything else it sent.
    assert_eq!(
        signed.headers,
        [
            ("user-ref", "cortex-webapp-user"),
            ("x-cortex-hmac-signature", "c2lnbmF0dXJl"),
            ("x-cortex-session", "session-1"),
            ("x-cortex-timestamp", "1760800000000"),
        ]
        .map(|(n, v)| (n.to_owned(), v.to_owned()))
    );
    // An identifier is matched as the application spells it in the address.
    let second = concat!(
        "/operations/execution/api/itineraries/it%3A2",
        "?documentType=Itinerary&itineraryId=it%3A2&serviceAreaId=area-1"
    );
    assert_eq!(
        day.signed(ORIGIN, &request(second)).map(|(r, _)| r),
        Some(Read::Itinerary(1))
    );
    // Or unescaped: the server reads both as the same itinerary.
    let unescaped = second.replacen("it%3A2?", "it:2?", 1);
    assert_eq!(
        day.signed(ORIGIN, &request(&unescaped)).map(|(r, _)| r),
        Some(Read::Itinerary(1))
    );
    let routes = concat!(
        "/operations/execution/api/route-summaries",
        "?historicalDay=false&localDate=2026-10-18&serviceAreaId=area-1&statsFromSummaries=true"
    );
    assert_eq!(
        day.signed(ORIGIN, &request(routes)).map(|(r, _)| r),
        Some(Read::Routes)
    );

    let query = "?documentType=Itinerary&itineraryId=it-1&serviceAreaId=area-1";
    let refused: Vec<(&str, Value)> = vec![
        (
            "a deeper path",
            request(&format!(
                "/operations/execution/api/itineraries/it-1/x{query}"
            )),
        ),
        (
            "a broken escape",
            request(&format!(
                "/operations/execution/api/itineraries/it%G1{query}"
            )),
        ),
        ("another origin", {
            let mut r = request(FIRST);
            r["url"] = json!(format!("https://logistics.amazon.co.uk{FIRST}"));
            r
        }),
        ("a POST", {
            let mut r = request(FIRST);
            r["method"] = json!("POST");
            r
        }),
        (
            "an itinerary not listed",
            request(
                "/operations/execution/api/itineraries/it-3?documentType=Itinerary&itineraryId=it-3&serviceAreaId=area-1",
            ),
        ),
        (
            "one itinerary's address asking for another",
            request(
                "/operations/execution/api/itineraries/it-1?documentType=Itinerary&itineraryId=it%3A2&serviceAreaId=area-1",
            ),
        ),
        (
            "another service area",
            request(
                "/operations/execution/api/itineraries/it-1?documentType=Itinerary&itineraryId=it-1&serviceAreaId=area-2",
            ),
        ),
        (
            "another day's routes",
            request(
                "/operations/execution/api/route-summaries?localDate=2026-10-17&serviceAreaId=area-1&statsFromSummaries=true",
            ),
        ),
        (
            "a missing parameter",
            request(
                "/operations/execution/api/itineraries/it-1?itineraryId=it-1&serviceAreaId=area-1",
            ),
        ),
        (
            "an extra parameter",
            request(&format!("{FIRST}&provider=company-2")),
        ),
        (
            "a repeated parameter",
            request(&format!("{FIRST}&serviceAreaId=area-1")),
        ),
        (
            "an unknown day flag",
            request(
                "/operations/execution/api/itineraries/it-1?documentType=Itinerary&historicalDay=1&itineraryId=it-1&serviceAreaId=area-1",
            ),
        ),
        ("a fragment", {
            let mut r = request(FIRST);
            r["url"] = json!(format!("{ORIGIN}{FIRST}#x"));
            r
        }),
        ("no signature", {
            let mut r = request(FIRST);
            r["headers"]
                .as_object_mut()
                .unwrap()
                .remove("X-Cortex-Hmac-Signature");
            r
        }),
        ("an empty session", {
            let mut r = request(FIRST);
            r["headers"]["X-Cortex-Session"] = json!("");
            r
        }),
        ("a header that is not text", {
            let mut r = request(FIRST);
            r["headers"]["X-Cortex-Timestamp"] = json!("1\r\nCookie: x");
            r
        }),
        ("a header sent twice", {
            let mut r = request(FIRST);
            r["headers"]["x-cortex-session"] = json!("session-2");
            r
        }),
    ];
    for (case, request) in refused {
        assert!(day.signed(ORIGIN, &request).is_none(), "{case}");
    }
}

fn throttled(retry: u64) -> WireError {
    WireError {
        refusal: Refusal::Unavailable,
        status: Some(429),
        retry_after: Some(Duration::from_secs(retry)),
    }
}
/// A read's authority that holds, or has gone, counting each time it is asked.
fn authority(holds: bool, asked: &Arc<AtomicUsize>) -> Box<Authority> {
    let asked = asked.clone();
    Box::new(move || {
        asked.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { dispatch_core::ensure(holds, "connection_changed", 409) })
    })
}

// A signed download starts only in a place at the account's gate, with the read's authority
// asked again as it takes one: none free leaves it unsent and unasked, a cooldown ends the
// attempt as throttled, and authority gone ends the read.
#[tokio::test]
async fn a_signed_download_takes_a_place_at_the_gate_and_asks_its_authority_there() {
    let throttle = Throttle::of("https://signed-admission.test", "company-1");
    let asked = Arc::new(AtomicUsize::new(0));
    // Another reader of the account holds every place its gate has.
    let mut held = Vec::new();
    for _ in 0..throttle.gate.width() {
        held.push(throttle.gate.admit().await);
    }
    let none = throttle.admitted_now(&*authority(true, &asked)).await;
    assert!(matches!(none, Ok(None)));
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    held.pop();
    let placed = throttle.admitted_now(&*authority(true, &asked)).await;
    assert!(matches!(placed, Ok(Some(_))));
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    drop(placed);
    let gone = throttle.admitted_now(&*authority(false, &asked)).await;
    assert!(matches!(gone, Err(Failure::Stopped(error)) if error.code == "connection_changed"));
    throttle.gate.throttled(Duration::from_secs(30));
    let cooling = throttle.admitted_now(&*authority(true, &asked)).await;
    assert!(matches!(cooling, Err(Failure::Throttled(_))));
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

// A throttle a signed download meets cools the account for every reader. Any other refusal
// leaves the gate as it was.
#[tokio::test]
async fn a_throttled_signed_download_cools_the_account() {
    let throttle = Throttle::of("https://signed-throttle.test", "company-1");
    let admitted = throttle.gate.admit().await;
    let failed = sent(&throttle, ITINERARY, admitted, || async {
        Err(Refusal::Unavailable.into())
    })
    .await;
    assert!(matches!(failed, Err(Refusal::Unavailable)));
    assert!(throttle.gate.cooldown().is_none());
    let admitted = throttle.gate.admit().await;
    let refused = sent(&throttle, ITINERARY, admitted, || async {
        Err(throttled(30))
    })
    .await;
    assert!(matches!(refused, Err(Refusal::Unavailable)));
    assert!(throttle.gate.cooling());
}

// Before an attempt a cooldown is waited out, with what a throttle added to it meanwhile, and
// the attempt asks for fewer at once. The read waits two minutes on throttling in all, with
// no pause added to a cooldown: one past what is left of them fails it as throttled and stays
// with the gate. Authority gone while it waited ends the read.
#[tokio::test(start_paused = true)]
async fn an_attempt_waits_a_cooldown_out_within_what_the_whole_read_may_wait() {
    let throttle = Throttle::of("https://signed-cooldown.test", "company-1");
    let asked = Arc::new(AtomicUsize::new(0));
    let started = Instant::now();
    throttle.gate.throttled(Duration::from_secs(10));
    let holds = authority(true, &asked);
    let (waited, ()) = tokio::join!(cooled(&throttle, &*holds, true), async {
        tokio::time::sleep(Duration::from_secs(5)).await;
        throttle.gate.throttled(Duration::from_secs(20));
    });
    waited.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(25));
    assert!(throttle.gate.cooldown().is_none());
    assert_eq!(throttle.gate.width(), 2);
    assert_eq!(asked.load(Ordering::SeqCst), 1);

    // 25 of its 120 seconds are spent, and 95 more are all that is left.
    throttle.gate.throttled(Duration::from_secs(95));
    cooled(&throttle, &*holds, true).await.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(120));
    throttle.gate.throttled(Duration::from_secs(1));
    let longer = cooled(&throttle, &*holds, true).await;
    assert_eq!(longer.unwrap_err().code, "cortex_throttled");
    assert!(throttle.gate.cooling());
    assert_eq!(asked.load(Ordering::SeqCst), 2);

    let throttle = Throttle::of("https://signed-authority.test", "company-1");
    throttle.gate.throttled(Duration::from_secs(10));
    let gone = cooled(&throttle, &*authority(false, &asked), false).await;
    assert_eq!(gone.unwrap_err().code, "connection_changed");
}

// Cortex unavailable with no cooldown at the gate is left a moment before the next attempt;
// a first attempt, or one after a healthy one, starts at once. A cooldown another reader's
// throttle starts during the pause is waited out too, or ends the read when it is past what
// the read may wait.
#[tokio::test(start_paused = true)]
async fn an_attempt_after_an_unavailable_cortex_pauses_when_no_cooldown_is_waited() {
    let throttle = Throttle::of("https://signed-pause.test", "company-1");
    let asked = Arc::new(AtomicUsize::new(0));
    let holds = authority(true, &asked);
    let started = Instant::now();
    cooled(&throttle, &*holds, false).await.unwrap();
    assert_eq!(started.elapsed(), Duration::ZERO);
    cooled(&throttle, &*holds, true).await.unwrap();
    assert_eq!(started.elapsed(), RETRY_PAUSE);
    assert_eq!(throttle.gate.width(), 4);

    let started = Instant::now();
    let (waited, ()) = tokio::join!(cooled(&throttle, &*holds, true), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        throttle.gate.throttled(Duration::from_secs(10));
    });
    waited.unwrap();
    assert_eq!(started.elapsed(), Duration::from_secs(11));
    assert_eq!(throttle.gate.width(), 2);
    let (longer, ()) = tokio::join!(cooled(&throttle, &*holds, true), async {
        tokio::time::sleep(Duration::from_secs(1)).await;
        throttle.gate.throttled(Duration::from_secs(200));
    });
    assert_eq!(longer.unwrap_err().code, "cortex_throttled");
    assert!(throttle.gate.cooling());
}

// Cortex asking for a person ends the read, where any other refusal is left to the second
// attempt, and then to the application's moves.
#[tokio::test]
async fn a_signed_download_asked_for_a_person_ends_the_read() {
    let (scope, listed) = (scope(), [("it-1".to_owned(), "t-1".to_owned())]);
    let mut read = SignedDay {
        itineraries: vec![None],
        routes: None,
    };
    let mut signing = Signing {
        day: &Day::new(&scope, &listed),
        read: &mut read,
        bytes: &CaptureBudget::new(0).unwrap(),
        metrics: &Recorder::new(&json!({})),
        progress: &|_, _| async { Ok(()) },
        throttle: &Arc::new(Throttle::of("https://signed-person.test", "company-1")),
        check: &|| Box::pin(async { Ok(()) }),
        attempt: 1,
        throttled: false,
        signed_out: false,
    };
    let refused = |label| Ok((Read::Itinerary(0), Err(Refusal::Unreadable(label))));
    signing.take(refused("http_status")).await.unwrap();
    let person = signing.take(refused(CAPTCHA)).await;
    assert_eq!(person.unwrap_err().code, "captcha_required");
}
