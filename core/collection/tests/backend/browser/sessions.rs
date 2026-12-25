//! A live reader's browsers close as it stops reading, each on its own: one whose worker is
//! busy, as while its browser still starts, is closed to its hook at once and holds up no other
//! DSP's close. A browser's place is another's once it closes, or waits on a person. A live
//! reader's browser waits for its place, where any other's start is turned away. A job
//! reading with a saved session waits for the next place when it needs a page, until it closes,
//! and one that lost its authority as a page was needed starts no browser. A job its owner
//! verified collects again beside no more than the server collects at once. A session that closed
//! stays closed, whatever its driver answers then, and takes no browser's place again. A connection
//! left to its owner as a sign-in was under way stays theirs, however that ends.
use super::{session::Status, *};
use crate::{
    collection::{jobs::JOBS_AT_ONCE, metrics::SavedSession, readers::turn::Turn},
    testing,
};
use futures_util::FutureExt;
use serde_json::{Value, json};
use std::{sync::atomic::AtomicBool, task::Poll};
use tokio::sync::watch;

const READER: &str = "probe.routes";

/// A reader's browser for `dsp`, registered as `Reading::browser` registers one.
fn opened(state: &State, dsp: &str) -> Arc<Session> {
    registered(state, dsp, Some(READER), true)
}
/// A ready session for `dsp`, opened by `reader` or else a job, registered as a start
/// registers one.
pub(super) fn registered(
    state: &State,
    dsp: &str,
    reader: Option<&'static str>,
    browserless: bool,
) -> Arc<Session> {
    let provider = Provider::new("probe_site");
    let (cancel, _) = watch::channel(false);
    let session = Arc::new(Session {
        id: format!("run_{dsp}"),
        dsp: dsp.into(),
        provider,
        revision: 1,
        timezone: "America/Chicago".into(),
        run: state
            .config
            .environment_root()
            .join("browser-runs")
            .join(dsp),
        profile: std::path::PathBuf::new(),
        process_id: std::sync::atomic::AtomicU32::new(0),
        observed_pss: std::sync::atomic::AtomicU64::new(0),
        place: Mutex::default(),
        browser_exited: std::sync::atomic::AtomicBool::new(false),
        status: Mutex::new(Status::Ready),
        worker: AsyncMutex::new(None),
        commands: Semaphore::new(32),
        cancel,
        browserless: AtomicBool::new(browserless),
        saved: Mutex::new(None),
        started: std::time::Instant::now(),
        last_used: Mutex::new(std::time::Instant::now()),
        collecting: std::sync::atomic::AtomicBool::new(true),
        reader,
        credential_lease: Mutex::new(Some(tempfile::tempfile().unwrap())),
    });
    let mut sessions = state.browsers.sessions.lock().unwrap();
    sessions.insert(provider.key(dsp), session.clone());
    session
}
fn leased(session: &Session) -> bool {
    session.credential_lease.lock().unwrap().is_some()
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_readers_browser_still_starting_holds_up_no_other_dsps_close() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let (starting, other) = (opened(&state, "dsp_starting"), opened(&state, "dsp_other"));
    // Its worker is busy, as while its browser still starts.
    let worker = starting.worker.lock().await;
    state.close_reader_browsers("dsp_starting", READER);
    state.close_reader_browsers("dsp_other", READER);
    tokio::time::sleep(Duration::from_millis(1)).await;
    // The other has closed whole; the first is closed to its hook, and gone from the server's
    // browsers, though it lets go of its sign-in only once its worker is free.
    assert!(other.closed() && !leased(&other));
    assert!(starting.closed() && leased(&starting));
    assert_eq!(state.browsers.active(), 0);
    drop(worker);
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert!(!leased(&starting));
}

#[tokio::test]
async fn a_job_needing_a_page_has_the_next_browsers_place() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    // Other DSPs' browsers hold every place the server has.
    let mut busy: Vec<_> = (0..state.config.browser_capacity)
        .map(|_| state.browsers.place().unwrap())
        .collect();
    let job = registered(&state, "dsp_saved", None, true);
    job.became(SavedSession::Browserless);
    let authority = ProviderAuthority::Job {
        id: "job_saved".into(),
        owner: "worker".into(),
    };
    let mut page = Box::pin(state.browser_for(&job, &authority));
    assert!(page.as_mut().now_or_never().is_none());
    busy.pop();
    // The place is the waiting job's, though another asks before it goes on.
    let newcomer = state.browsers.place().unwrap_err();
    assert_eq!(newcomer.code, "browser_capacity_busy");
    let refused = page.await.unwrap_err();
    assert_ne!(refused.code, "browser_capacity_busy");
}

#[tokio::test]
async fn a_live_readers_browser_waits_for_the_next_place_where_others_are_turned_away() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let mut busy: Vec<_> = (0..state.config.browser_capacity)
        .map(|_| state.browsers.place().unwrap())
        .collect();
    let refused = state.browsers.place_to_start().await.unwrap_err();
    assert_eq!(refused.code, "browser_capacity_busy");
    let reads = Arc::new(Semaphore::new(1));
    let turn = reads.clone().try_acquire_owned().unwrap();
    let time = Duration::from_secs(60);
    let turn = Turn::new(&reads, turn, tokio::time::Instant::now() + time, time);
    let mut place = Box::pin(turn.run(state.browsers.place_to_start()));
    assert!(place.as_mut().now_or_never().is_none());
    busy.pop();
    drop(place.await.unwrap().unwrap());
}

#[tokio::test]
async fn a_job_closed_while_it_waits_for_a_browser_waits_no_more() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let _busy: Vec<_> = (0..state.config.browser_capacity)
        .map(|_| state.browsers.place().unwrap())
        .collect();
    let job = registered(&state, "dsp_saved", None, true);
    let authority = ProviderAuthority::Job {
        id: "job_saved".into(),
        owner: "worker".into(),
    };
    let mut page = Box::pin(state.browser_for(&job, &authority));
    assert!(page.as_mut().now_or_never().is_none());
    state.browsers.revoke_current(&job).await;
    // Every place is still another's.
    assert_eq!(page.await.unwrap_err().code, "job_cancelled");
}

/// A driver whose sign-in asks for a code, and is ready once it is given one.
struct AsksForACode;
impl Driver for AsksForACode {
    fn request(&mut self, command: Command) -> Pending<'_, Event> {
        let answer = if matches!(command, Command::Start { .. }) {
            Event::Challenge
        } else {
            Event::Ready
        };
        Box::pin(async move { Ok(answer) })
    }
    fn collect<'a>(&'a mut self, _: &'a Run<'a>) -> Pending<'a, Collected> {
        Box::pin(async { Err(Error::new("operation_failed", 500)) })
    }
    fn browser(&self) -> Option<&browseros::Session> {
        None
    }
}

#[tokio::test]
async fn a_browser_waiting_on_a_person_or_closed_leaves_its_place_to_another() {
    testing::install(&[], &[]);
    let (_root, store, dsp) = testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let session = registered(&state, &dsp, None, false);
    session.hold_place(state.browsers.place().unwrap());
    *session.worker.lock().await = Some(Box::new(AsksForACode));
    let whole = state.config.browser_capacity;
    assert_eq!(state.browsers.places(), whole - 1);
    let member = ProviderAuthority::Reader {
        reader: READER,
        feature: "stand_in",
    };
    let ask = async |command: Command| {
        let asked = session.request_guarded(command, 5, &state, &member);
        asked.await.unwrap()
    };
    ask(Command::Start {
        credentials: Value::Null,
        owner_retry: false,
    })
    .await;
    assert_eq!(state.browsers.places(), whole);
    ask(Command::Verify {
        code: "123456".into(),
    })
    .await;
    assert_eq!(state.browsers.places(), whole - 1);
    session.browser_exited();
    assert_eq!(state.browsers.places(), whole);
}

/// A driver whose session closes just as it answers that it is signed in.
struct ClosesAsItAnswers(std::sync::Weak<Session>);
impl Driver for ClosesAsItAnswers {
    fn request(&mut self, _: Command) -> Pending<'_, Event> {
        Box::pin(async {
            // Its close waits for the driver, busy answering.
            let session = self.0.upgrade().unwrap();
            assert!(session.close().now_or_never().is_none());
            Ok(Event::Ready)
        })
    }
    fn collect<'a>(&'a mut self, _: &'a Run<'a>) -> Pending<'a, Collected> {
        Box::pin(async { Err(Error::new("operation_failed", 500)) })
    }
    fn browser(&self) -> Option<&browseros::Session> {
        None
    }
}

#[tokio::test]
async fn an_answer_that_comes_as_its_session_closes_leaves_it_closed() {
    testing::install(&[], &[]);
    let (_root, store, dsp) = testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let session = registered(&state, &dsp, None, true);
    *session.worker.lock().await = Some(Box::new(ClosesAsItAnswers(Arc::downgrade(&session))));
    let reader = ProviderAuthority::Reader {
        reader: READER,
        feature: "stand_in",
    };
    let start = Command::Start {
        credentials: Value::Null,
        owner_retry: false,
    };
    let answered = session.request_guarded(start, 5, &state, &reader).await;
    let refused = answered.err().map(|error| error.code);
    assert_eq!(refused.as_deref(), Some("verification_expired"));
    assert!(session.closed());
}

/// A job `worker` runs, of a DSP of its own.
fn job_run(store: &Store, id: &str) {
    store
        .jobs
        .exec(
            "INSERT INTO jobs(id,dsp_id,environment,kind,status,available_at,created_at,release,\
             connection_revision,idempotency_key,request,lease_owner) \
             VALUES (?1,?1,'preview','probe_site.collect','running',0,'','',1,?1,'{}','worker')",
            [id],
        )
        .unwrap();
}

#[tokio::test]
async fn a_verified_job_collects_again_once_there_is_room_for_it() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let session = registered(&state, "dsp_verified", None, false);
    session.set_status(Status::Challenge).unwrap();
    job_run(&store, "job_verified");
    let metrics = crate::collection::metrics::Recorder::new(&json!({}));
    let mut verified = Box::pin(session.verified(&state, "job_verified", "worker", &metrics));
    assert!(verified.as_mut().now_or_never().is_none());
    // As many as the server collects at once started while it waited.
    let others: Vec<_> = (0..JOBS_AT_ONCE).map(|n| format!("job_{n}")).collect();
    others.iter().for_each(|id| job_run(&store, id));
    let _busy: Vec<_> = (1..state.config.browser_capacity)
        .map(|_| state.browsers.place().unwrap())
        .collect();
    session.hold_place(state.browsers.place().unwrap());
    session.set_status(Status::Ready).unwrap();
    let running = || {
        let running = "SELECT count(*) FROM jobs WHERE status='running'";
        store.jobs.count(running, []).unwrap()
    };
    let others = async {
        // One of them needs a page: it has the browser's place the verified job can't use yet.
        let page = state.browsers.next_place().await.unwrap();
        assert_eq!(running(), JOBS_AT_ONCE as i64);
        assert!(session.place.lock().unwrap().is_none());
        drop(page);
        testing::set_job_status(&store, &others[0], "succeeded").unwrap();
    };
    // Neither ends if the verified job keeps its browser's place.
    let both = futures_util::future::join(verified, others);
    let (resumed, ()) = tokio::time::timeout(Duration::from_secs(10), both)
        .await
        .unwrap();
    resumed.unwrap();
    assert_eq!(running(), JOBS_AT_ONCE as i64);
    assert_eq!(state.browsers.places(), 0);
}

#[tokio::test]
async fn a_verified_job_that_closes_as_it_resumes_holds_no_browsers_place() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let session = registered(&state, "dsp_verified", None, false);
    session.set_status(Status::Challenge).unwrap();
    job_run(&store, "job_verified");
    let metrics = crate::collection::metrics::Recorder::new(&json!({}));
    let mut verified = Box::pin(session.verified(&state, "job_verified", "worker", &metrics));
    assert!(verified.as_mut().now_or_never().is_none());
    session.set_status(Status::Ready).unwrap();
    // As far as asking for its job to run again, once it found the session ready.
    let last_used = || *session.last_used.lock().unwrap();
    let before = last_used();
    std::future::poll_fn(|cx| {
        assert!(verified.as_mut().poll(cx).is_pending());
        if last_used() == before {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    session.close().await;
    drop(verified.await);
    assert_eq!(state.browsers.places(), state.config.browser_capacity);
}

#[tokio::test]
async fn a_sign_in_under_way_lifts_nothing_from_a_connection_left_to_its_owner() {
    testing::install(&[], &[]);
    let (_root, store, dsp) = testing::bootstrapped();
    let state = State::new(store.config.clone()).unwrap();
    let session = registered(&state, &dsp, None, true);
    testing::ready_connection(&store, &dsp, session.provider).unwrap();
    // A live read is asked for a person meanwhile.
    state.left_to_owner(&dsp, session.provider, 1).await;
    let connection = || json!(store.connection_for(&dsp, session.provider).unwrap());
    let left = connection();
    assert_eq!(left["error"], "captcha_required");
    // The sign-in ends well.
    let job = ProviderAuthority::Reader {
        reader: READER,
        feature: "stand_in",
    };
    let ended = state.browser_result(&session, &Ok(Event::Ready), &job);
    assert_eq!(ended.await.unwrap_err().code, "captcha_required");
    assert_eq!(connection(), left);
    // It never ends, and is swept away.
    session.close().await;
    state.expire_browsers().await;
    assert_eq!(state.browsers.active(), 0);
    assert_eq!(connection(), left);
}

/// A driver reading with a saved session whose collection needs a page.
struct NeedsPage;
impl Driver for NeedsPage {
    fn request(&mut self, _: Command) -> Pending<'_, Event> {
        Box::pin(async { Err(Error::new(crate::Code::BrowserRequired.as_str(), 409)) })
    }
    fn collect<'a>(&'a mut self, _: &'a Run<'a>) -> Pending<'a, Collected> {
        Box::pin(async { Err(Error::new(crate::Code::BrowserRequired.as_str(), 409)) })
    }
    fn browser(&self) -> Option<&browseros::Session> {
        None
    }
}

#[tokio::test]
async fn a_revoked_job_needing_a_page_starts_no_browser() {
    testing::install(&[], &[]);
    let (_root, store) = testing::store();
    let state = State::new(store.config.clone()).unwrap();
    let job = registered(&state, "dsp_saved", None, true);
    job.became(SavedSession::Browserless);
    job.collecting.store(false, Ordering::SeqCst);
    *job.worker.lock().await = Some(Box::new(NeedsPage));
    let metrics = crate::collection::metrics::Recorder::new(&json!({}));
    // A job no worker holds, as one cancelled while its collection read.
    let refused = job
        .collect(&state, "job_saved", "worker", &metrics, &json!({}), 1)
        .await;
    assert_eq!(
        refused.err().map(|error| error.code).as_deref(),
        Some("job_not_found")
    );
    assert!(job.browserless());
    assert_eq!(job.saved_session(), Some(SavedSession::Browserless));
}
