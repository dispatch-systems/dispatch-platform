//! A DSP's live route data through its days as the server reads it, on time the test moves, with
//! Cortex in fixture mode: each read is the fixture's lists of the day, read in the DSP's browser,
//! and never Amazon. Each day's first read empties live route data of the day before; reads are kept
//! on the DSP's grid through its window. Stopping ends live work without queuing a collection or
//! clearing the last read. Restarting inside the window resumes it, restarting after it honors the
//! original stop. Switching off the feature or its Cortex connection halts reads.
//! Each day is the day Routes reckons too, pinned as the test moves to it. What Routes keeps is
//! read as other features read it, through its contracts.
//! A program of its own, as its registry holds the parts it names, and a program holds one.
use dispatch_core::{
    Changes, Result, State,
    collection::readers,
    db,
    foundation::clock,
    manifest::settings::Section,
    settings::{self, Saved},
    testing,
};
use dispatch_cortex::{self as cortex, routes::Mode};
use dispatch_routes::RoutesStore;
use dispatch_routes_contract as routes;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde_json::{Value, json};
use std::{sync::Arc, time::Duration};
use tokio::{sync::watch, task::JoinHandle, time::Instant};

const EVERY: Duration = Duration::from_secs(5 * 60);
const MINUTE: Duration = Duration::from_secs(60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
const SECOND: Duration = Duration::from_secs(1);
/// How the fixture's routes progress, as each read shows them.
const READ: &str = "ON_TIME";
/// How a read kept before shows them.
const BEFORE: &str = "AT_RISK";

/// The time as the readers keep it: the system's, moved on as the paused timers are, and not by
/// the real time the test spends meanwhile.
fn now() -> i64 {
    let (timers, system) = (Instant::now().into_std(), std::time::Instant::now());
    let ahead = match timers.checked_duration_since(system) {
        Some(ahead) => ahead.as_millis() as i64,
        None => -(system.duration_since(timers).as_millis() as i64),
    };
    db::now() + ahead
}

/// Live Route Data's section of Settings, as its manifest declares it.
fn collection() -> &'static Section {
    let mut sections = dispatch_live_route_data::FEATURE.settings.iter();
    sections
        .find(|section| section.id == "live_route_data.collection")
        .unwrap()
}

struct Server {
    _root: tempfile::TempDir,
    state: Arc<State>,
    owner: String,
    dsp: String,
    /// Where the DSP is: where it's late morning now, so a window keeps to one day.
    zone: TimeZone,
    revision: i64,
    stop: watch::Sender<bool>,
    readers: Option<JoinHandle<Result<()>>>,
    /// When the readers last started, which plan again each minute from then.
    since: Instant,
}
impl Server {
    /// A DSP at a station, its Cortex connected, Routes and Live Route Data on, and its live
    /// route data holding a read from before: the readers not started yet.
    async fn start() -> Self {
        testing::install(
            &[&cortex::COLLECTOR],
            &[
                &dispatch_routes::FEATURE,
                &dispatch_live_route_data::FEATURE,
            ],
        );
        let (root, store, dsp) = testing::bootstrapped();
        let owner = testing::platform_owner(&store);
        let hour = i32::from(clock::local(&TimeZone::UTC, now()).hour());
        // Etc/GMT-N is N hours ahead of UTC: here it's eleven, and some minutes.
        let zone = clock::zone(&format!("Etc/GMT{:+}", hour - 11)).unwrap();
        testing::set_dsp(
            &store,
            &dsp,
            "Live DSP",
            zone.iana_name().unwrap_or_default(),
        )
        .unwrap();
        store
            .set_profile(
                &dsp,
                json!({"stationCode":"TST1","abbreviation":"LIVE","setupRequired":false}),
            )
            .unwrap();
        let credentials = json!({"username":"fixture@example.test","password":"fixture-password"});
        testing::connect(&store, &dsp, cortex::PROVIDER, &credentials).unwrap();
        for feature in ["routes", "live_route_data"] {
            store.set_feature(&dsp, feature, true, &owner).unwrap();
        }
        let state = State::new(store.config.clone()).unwrap();
        let (stop, _) = watch::channel(false);
        Self {
            _root: root,
            state,
            owner,
            dsp,
            zone,
            revision: 0,
            stop,
            readers: None,
            since: Instant::now(),
        }
    }
    fn run_readers(&mut self) {
        self.since = Instant::now();
        self.stop.send_replace(false);
        let readers = readers::start(self.state.clone(), self.stop.subscribe());
        self.readers = Some(tokio::spawn(readers));
    }
    /// Stops the readers, as the server does as it stops.
    async fn stop_readers(&mut self) {
        self.stop.send_replace(true);
        self.readers.take().unwrap().await.unwrap().unwrap();
    }
    /// Saves the DSP's Collection section with `values`.
    async fn save(&mut self, values: Value) {
        let (dsp, owner, revision) = (self.dsp.clone(), self.owner.clone(), self.revision);
        let saved = self
            .state
            .write(Changes::Everything, move |db| {
                settings::save(db, &dsp, &owner, collection(), &values, revision, true)
            })
            .await
            .unwrap();
        let Saved::Saved { revision, .. } = saved else {
            panic!("saved without asking")
        };
        self.revision = revision;
    }
    async fn switch(&self, on: bool) {
        let (dsp, owner) = (self.dsp.clone(), self.owner.clone());
        self.state
            .write(Changes::Everything, move |db| {
                db.set_feature(&dsp, "live_route_data", on, &owner)
                    .map(drop)
            })
            .await
            .unwrap();
    }
    /// The local time `minutes` whole minutes past the current one where the DSP is, and when
    /// that is.
    fn at(&self, minutes: i64) -> (String, Instant) {
        let now = now();
        let minute = now - now.rem_euclid(60_000) + minutes * 60_000;
        let local = clock::local(&self.zone, minute);
        let when = Instant::now() + Duration::from_millis((minute - now) as u64);
        (local.strftime("%H:%M").to_string(), when)
    }
    /// Keeps a read of today in live route data, as a reader before this one left it: its
    /// routes `BEFORE`, collected two hours from now, so no read before then changes it.
    async fn kept_before(&self) {
        let dsp = self.dsp.clone();
        let (request, revision) = self
            .state
            .read(move |db| {
                let request = dispatch_routes::live_request(db, &dsp)?;
                Ok((request, db.connection_revision(&dsp, cortex::PROVIDER)?))
            })
            .await
            .unwrap();
        let mut lists = cortex::routes::fixture(&request).unwrap().lists;
        let listed = lists.summaries["itinerarySummaries"].as_array_mut();
        for summary in listed.unwrap() {
            summary["progressStatus"] = json!(BEFORE);
        }
        lists.started_at += 2 * 60 * 60 * 1000;
        lists.finished_at = lists.started_at;
        dispatch_routes::keep_live(&self.state, &self.dsp, lists, revision.unwrap())
            .await
            .unwrap();
    }
    /// The collections of routes waiting for the DSP, by their keys.
    async fn queued(&self) -> Vec<String> {
        let dsp = self.dsp.clone();
        let queued = self.state.read(move |db| {
            let jobs = db.active_job_ids(&dsp, cortex::routes::JOB_KIND)?;
            let row = |job: &String| Ok(db.job_row(job, Some(&dsp))?.idempotency_key);
            jobs.iter().map(row).collect()
        });
        queued.await.unwrap()
    }
    /// The last read's assignments and stop, also available after the live day ends.
    async fn retained(&self) -> (routes::LastRead, routes::DayPhones) {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| {
                let live = routes::live_for_dsp(db, &dsp)?.unwrap();
                let last = live.last_read(db, &dsp)?.unwrap();
                let phones = live.day_phones(db, &dsp, &last.day)?;
                Ok((last, phones))
            })
            .await
            .unwrap()
    }
    /// Fills the DSP's queue with collections of days before today, or ends them.
    async fn full(&self, on: bool) {
        let dsp = self.dsp.clone();
        let days = dispatch_core::manifest::MIN_QUEUE_CAPACITY;
        self.state
            .write(Changes::Everything, move |db| match on {
                true => db
                    .enqueue_routes(&dsp, None, "before", None, Mode::Final, days)
                    .map(drop),
                false => testing::set_every_status(db, "cancelled"),
            })
            .await
            .unwrap();
    }
    /// How the first driver's route progresses in live route data: none while it holds no day.
    async fn live(&self) -> Option<String> {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| {
                let live = routes::live_for_dsp(db, &dsp)?.expect("Routes is on");
                Ok(first(live.day(db, &dsp)?))
            })
            .await
            .unwrap()
    }
    /// The day live route data holds: none while it holds none.
    async fn live_day(&self) -> Option<String> {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| {
                let live = routes::live_for_dsp(db, &dsp)?.expect("Routes is on");
                live.live_day(db, &dsp)
            })
            .await
            .unwrap()
    }
    /// How the first driver's route progresses on `day` in historical route data.
    async fn history(&self, day: Date) -> Option<String> {
        let dsp = self.dsp.clone();
        self.state
            .read(move |db| {
                let history = routes::for_dsp(db, &dsp)?.expect("Routes is on");
                Ok(first(history.day(db, &dsp, &day.to_string())?))
            })
            .await
            .unwrap()
    }
    /// Disables the DSP's Cortex connection, as its owner does, or connects it again.
    async fn connected(&self, on: bool) {
        let dsp = self.dsp.clone();
        self.state
            .write(Changes::Everything, move |db| match on {
                true => testing::ready_connection(db, &dsp, cortex::PROVIDER),
                false => testing::disable_connection(db, &dsp, cortex::PROVIDER),
            })
            .await
            .unwrap();
    }
    /// The readers' last plan before `at`: they plan again each minute from their start.
    fn plan_before(&self, at: Instant) -> Instant {
        let minutes = ((at - self.since).as_millis() - 1) / 60_000;
        self.since + Duration::from_secs(minutes as u64 * 60)
    }
    /// The day the DSP's clocks show at `at`, whatever day is pinned.
    fn day(&self, at: i64) -> Date {
        clock::local(&self.zone, at).date()
    }
    /// The DSP's reads of today as the server records them, in order.
    async fn records(&self) -> Vec<testing::LiveRead> {
        let dsp = self.dsp.clone();
        let reads = self.state.read(move |db| testing::live_reads(db, &dsp));
        let mut reads = reads.await.unwrap();
        reads.retain(|read| self.day(read.at) == self.day(now()));
        reads
    }
}
/// How the first driver's route progresses on `driven`.
fn first(driven: routes::Driven) -> Option<String> {
    let mut routes = driven.routes.into_iter();
    routes
        .find(|route| route.driver_id == "driver-1")
        .and_then(|route| route.progress)
}
async fn until(at: Instant) {
    tokio::time::sleep_until(at).await;
}
/// When a read the server recorded at `at` began.
fn instant(at: i64) -> Instant {
    let now = now();
    if at >= now {
        Instant::now() + Duration::from_millis((at - now) as u64)
    } else {
        Instant::now() - Duration::from_millis((now - at) as u64)
    }
}

/// Pins today, where the DSP is, as the day the readers read now: the day Routes reckons in.
fn pin(server: &Server) -> Date {
    let today = server.day(now());
    testing::pin_today(Some(today));
    today
}

#[cfg_attr(target_os = "macos", ignore = "paused clock races I/O; CI runs it")]
#[tokio::test(start_paused = true)]
async fn a_dsps_live_route_data_through_its_days() {
    let mut server = Server::start().await;
    let first_day = pin(&server);
    server.kept_before().await;
    assert_eq!(server.live().await.as_deref(), Some(BEFORE));
    let ((start, open), (stop, close)) = (server.at(10), server.at(40));
    let window = json!({"start":start,"stop":stop,"every":"5"});
    server.save(window).await;
    server.run_readers();

    // The day's first read empties live route data of the day before, and is kept.
    until(open + MINUTE).await;
    assert_eq!(server.live().await.as_deref(), Some(READ));
    assert_eq!(server.live_day().await, Some(first_day.to_string()));
    let (first_read, phones) = server.retained().await;
    assert!(first_read.started_at.is_some());
    assert!(first_read.stopped_at.is_none());
    assert!(matches!(&phones, routes::DayPhones::Read(assigned) if !assigned.is_empty()));
    // Every read through the window is kept on the DSP's grid: each the fixture's lists of the
    // day, read in the DSP's browser.
    until(close + 6 * MINUTE).await;
    let reads = server.records().await;
    assert_eq!(reads.len(), 6, "{reads:?}");
    for read in &reads {
        assert_eq!(read.outcome, "kept");
        let counted = (&read.counts["listed"], &read.counts["browser"]);
        assert_eq!(counted, (&json!(2), &json!(1)), "{read:?}");
    }
    for pair in reads.windows(2) {
        assert!((pair[1].at - pair[0].at - EVERY.as_millis() as i64).abs() <= 1000);
    }
    // Only live work ends. No job, and the last driver assignments survive a restart.
    assert!(server.queued().await.is_empty());
    assert_eq!(server.history(first_day).await, None);
    assert_eq!(server.live_day().await, None);
    let retained = server.retained().await;
    assert_eq!(retained.0.day, first_day.to_string());
    assert_eq!(retained.0.started_at, first_read.started_at);
    assert!(retained.0.stopped_at.is_some());
    assert_eq!(retained.1, phones);
    server.stop_readers().await;
    server.run_readers();
    // Stopped, the day reads no more, though its stop is moved past now; moved back, the next
    // day's window is as before.
    let (later, until_later) = server.at(20);
    server.save(json!({"stop":later})).await;
    until(until_later + 6 * MINUTE).await;
    assert_eq!(server.records().await.len(), 6);
    assert_eq!(server.live_day().await, None);
    assert!(server.queued().await.is_empty());
    assert_eq!(server.retained().await, retained);
    server.save(json!({"stop":stop})).await;

    // The next day's first read empties live route data again.
    let (open, close) = (open + DAY, close + DAY);
    until(open - MINUTE).await;
    let second_day = pin(&server);
    assert_eq!(second_day, first_day.tomorrow().unwrap());
    server.kept_before().await;
    until(open + MINUTE).await;
    assert_eq!(server.live().await.as_deref(), Some(READ));
    assert_eq!(server.live_day().await, Some(second_day.to_string()));
    // Started again inside its window, it reads on with the day as it was, emptying nothing.
    server.kept_before().await;
    let first = instant(server.records().await[0].at);
    until(first + MINUTE).await;
    server.stop_readers().await;
    // Half a minute off the grid, so its plans each minute from then fall between its slots.
    until(first + 2 * MINUTE + 30 * SECOND).await;
    server.run_readers();
    until(first + EVERY + MINUTE).await;
    let reads = server.records().await;
    assert_eq!(reads.len(), 2, "{reads:?}");
    assert_eq!(reads[1].outcome, "kept");
    assert_eq!(server.live().await.as_deref(), Some(BEFORE));
    // The second stop also preserves the final live read.
    until(close + 6 * MINUTE).await;
    assert_eq!(server.records().await.len(), 6);
    assert!(server.queued().await.is_empty());
    assert_eq!(server.live().await.as_deref(), Some(BEFORE));
    assert_eq!(server.live_day().await, None);
    assert_eq!(server.retained().await.0.day, second_day.to_string());

    // Switched off inside the window, it reads no more.
    let (open, close) = (open + DAY, close + DAY);
    until(open - MINUTE).await;
    pin(&server);
    until(open + MINUTE).await;
    let reads = server.records().await;
    assert_eq!(reads.len(), 1);
    until(instant(reads[0].at) + MINUTE).await;
    server.switch(false).await;
    until(close + 6 * MINUTE).await;
    assert_eq!(server.records().await.len(), 1);

    // Nor once its Cortex connection is disabled inside the window: a read due before the next
    // minute's plan is refused, reading nothing, and none follows.
    let (open, close) = (open + DAY, close + DAY);
    until(open - MINUTE).await;
    let fourth_day = pin(&server);
    server.switch(true).await;
    until(open + MINUTE).await;
    let reads = server.records().await;
    assert_eq!(reads.len(), 1);
    let slot = instant(reads[0].at) + EVERY;
    until(server.plan_before(slot) + Duration::from_millis(1)).await;
    server.connected(false).await;
    until(slot + SECOND).await;
    let refused = server.records().await;
    assert_eq!(refused.len(), 2);
    assert_eq!(refused[1].code.as_deref(), Some("connection_required"));
    // Its delayed stop is replayed on restart once the connection is back.
    until(close + 6 * MINUTE).await;
    assert_eq!(server.records().await.len(), 2);
    assert!(server.queued().await.is_empty());
    assert_eq!(server.live_day().await, Some(fourth_day.to_string()));
    server.stop_readers().await;
    server.connected(true).await;
    server.run_readers();
    until(close + 8 * MINUTE).await;
    assert!(server.queued().await.is_empty());
    assert_eq!(server.live_day().await, None);
    assert_eq!(server.history(fourth_day).await, None);

    // A full queue has no bearing on the live reader's stop.
    let (open, close) = (open + DAY, close + DAY);
    until(open - MINUTE).await;
    let fifth_day = pin(&server);
    until(open + MINUTE).await;
    let first = instant(server.records().await[0].at);
    until(first + 5 * EVERY + SECOND).await;
    server.full(true).await;
    // Its stop is due as its window closes.
    until(first + 6 * EVERY + 30 * SECOND).await;
    assert_eq!(server.live_day().await, None);
    assert_eq!(server.retained().await.0.day, fifth_day.to_string());
    server.full(false).await;
    until(close + 6 * MINUTE).await;
    assert!(server.queued().await.is_empty());
    assert_eq!(server.records().await.len(), 6);
    testing::pin_today(None);
}
