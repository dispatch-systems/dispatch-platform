//! One open session with a provider: its driver, its browser if it runs one, and what is asked
//! of them while it stays open.
use super::{
    Collected, Command, Driver, Event, LONGEST_COLLECTION, Manager, Provider, ProviderAuthority,
    Run, start::Prepared,
};
use crate::{
    Changes, Error, Result, State,
    collection::{connections::Said, metrics::SavedSession},
    db::Store,
    ensure,
};
use serde_json::{Value, json};
use std::{
    fs::File,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore, watch};

/// Where a session stands with its provider.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Status {
    Starting,
    Ready,
    /// Waiting on a person to verify its sign-in.
    Challenge,
    Closed,
}

pub struct Session {
    pub id: String,
    pub dsp: String,
    pub provider: Provider,
    pub revision: i64,
    pub timezone: String,
    pub(super) run: PathBuf,
    /// Its browser's profile, which it starts from once it needs one.
    pub(super) profile: PathBuf,
    pub(super) process_id: std::sync::atomic::AtomicU32,
    pub(super) observed_pss: std::sync::atomic::AtomicU64,
    /// Its browser's place among those at work (`Manager::places`).
    pub(super) place: Mutex<Option<OwnedSemaphorePermit>>,
    /// Its driver closed the browser before the session ended.
    pub(super) browser_exited: std::sync::atomic::AtomicBool,
    pub(super) status: Mutex<Status>,
    pub(super) worker: AsyncMutex<Option<Box<dyn Driver>>>,
    pub(super) commands: Semaphore,
    pub(super) cancel: watch::Sender<bool>,
    // No browser runs in fixture mode, nor for a driver that needs none, nor while it reads
    // with the session a sign-in saved: nothing to take over, no memory to admit.
    pub(super) browserless: AtomicBool,
    /// What became of the session a sign-in saved, for a job that started from one: while it
    /// is `Browserless`, the job reads with it and starts its browser once a collection needs
    /// a page.
    pub(super) saved: Mutex<Option<SavedSession>>,
    pub(super) started: std::time::Instant,
    pub(super) last_used: Mutex<std::time::Instant>,
    pub(super) collecting: std::sync::atomic::AtomicBool,
    /// The live reader whose hook opened it, by its id: its own, which no job's end closes,
    /// and which closes as the reader stops for the DSP.
    pub(super) reader: Option<&'static str>,
    pub(super) credential_lease: Mutex<Option<Arc<File>>>,
    /// What its connection said before its sign-in began, until how that went is written, with the
    /// lease it signs in under: no other sign-in begins while this may still be put back.
    pub(super) said: Mutex<Option<(Said, Option<Arc<File>>)>>,
}
impl Session {
    /// A session about to start as `prepared`, holding its browser's `place` and its sign-in's
    /// `lease`; `reader` is the live reader opening it, if one is.
    pub(super) fn new(
        prepared: &Prepared,
        place: Option<OwnedSemaphorePermit>,
        lease: File,
        reader: Option<&'static str>,
    ) -> Self {
        let (cancel, _) = watch::channel(false);
        let run = &prepared.run;
        Self {
            id: run.file_name().unwrap().to_string_lossy().into_owned(),
            dsp: prepared.dsp.clone(),
            provider: prepared.provider,
            revision: prepared.revision,
            timezone: prepared.timezone.clone(),
            run: run.clone(),
            profile: prepared.profile.clone(),
            process_id: std::sync::atomic::AtomicU32::new(0),
            observed_pss: std::sync::atomic::AtomicU64::new(0),
            place: Mutex::new(place),
            browser_exited: AtomicBool::new(false),
            status: Mutex::new(Status::Starting),
            worker: AsyncMutex::new(None),
            commands: Semaphore::new(32),
            cancel,
            browserless: AtomicBool::new(prepared.browserless()),
            saved: Mutex::new(prepared.saved()),
            started: std::time::Instant::now(),
            last_used: Mutex::new(std::time::Instant::now()),
            collecting: AtomicBool::new(reader.is_some()),
            reader,
            credential_lease: Mutex::new(Some(Arc::new(lease))),
            said: Mutex::default(),
        }
    }
    pub fn observe_memory(&self, memory: &crate::collection::metrics::Memory) {
        if memory.complete {
            self.observed_pss.store(memory.pss, Ordering::Release);
        }
    }
    /// The browser left while the session continues, as a collection reading over
    /// HTTP does; it no longer needs memory held for it.
    pub fn browser_exited(&self) {
        // Stop sampling this PID while the driver finishes over HTTP.
        self.process_id.store(0, Ordering::Release);
        self.browser_exited.store(true, Ordering::Release);
        self.leave_place();
    }
    /// Holds `place` for its browser. Once closed it holds none, whatever it still waited on: its
    /// close already left the place it had.
    pub(super) fn hold_place(&self, place: OwnedSemaphorePermit) {
        let status = self.status.lock().expect("session status");
        if *status != Status::Closed {
            *self.place.lock().expect("browser place") = Some(place);
        }
    }
    /// Has its browser, if it runs one, at work again, a person done with it, a place free or
    /// not. Once closed it asks for none, which another may need meanwhile.
    fn retake_place(&self, browsers: &Manager) {
        let status = self.status.lock().expect("session status");
        if *status != Status::Closed {
            self.take_place(browsers);
        }
    }
    /// `retake_place`, its status locked and not closed.
    fn take_place(&self, browsers: &Manager) {
        let mut place = self.place.lock().expect("browser place");
        if place.is_none() && !self.browserless() {
            *place = browsers.place().ok();
        }
    }
    fn leave_place(&self) {
        self.place.lock().expect("browser place").take();
    }
    /// What its browser last used, while it has one.
    pub(super) fn resident(&self) -> Option<u64> {
        (!self.browserless() && !self.browser_exited.load(Ordering::Acquire))
            .then(|| self.observed_pss.load(Ordering::Acquire))
    }
    pub fn process_id(&self) -> Option<u32> {
        let id = self.process_id.load(Ordering::Acquire);
        (id != 0 && !self.closed()).then_some(id)
    }

    fn status(&self) -> Status {
        *self.status.lock().expect("session status")
    }
    /// Moves it on to `status`, unless it closed, which it stays: an answer its driver gave
    /// just before must not open it again.
    pub(super) fn set_status(&self, status: Status) -> Result<()> {
        let mut current = self.status.lock().expect("session status");
        ensure(*current != Status::Closed, "verification_expired", 409)?;
        *current = status;
        Ok(())
    }
    /// Moves it on to ready, unless it closed. If a person was signing it in, its browser is at
    /// work again by then: a job that sees it ready may find no room, and leave the place.
    fn signed_in(&self, browsers: &Manager) -> Result<()> {
        let mut current = self.status.lock().expect("session status");
        ensure(*current != Status::Closed, "verification_expired", 409)?;
        if *current == Status::Challenge {
            self.take_place(browsers);
        }
        *current = Status::Ready;
        Ok(())
    }
    pub fn ready(&self) -> bool {
        self.status() == Status::Ready
    }
    pub fn challenge(&self) -> bool {
        self.status() == Status::Challenge
    }
    pub fn closed(&self) -> bool {
        self.status() == Status::Closed
    }
    pub fn interactive(&self) -> bool {
        self.challenge() && !self.browserless()
    }
    pub(super) fn browserless(&self) -> bool {
        self.browserless.load(Ordering::Acquire)
    }
    /// What became of the session a sign-in saved, for a job that started from one.
    pub fn saved_session(&self) -> Option<SavedSession> {
        *self.saved.lock().expect("saved session")
    }
    /// It reads with the session a sign-in saved, with no browser yet.
    pub(super) fn saved(&self) -> bool {
        self.saved_session() == Some(SavedSession::Browserless)
    }
    pub(super) fn became(&self, saved: SavedSession) {
        *self.saved.lock().expect("saved session") = Some(saved);
    }
    /// Refuses its next step once it closed, the authority it acts for was revoked, or its
    /// connection moved on from its revision, as while it waited on the provider: what it
    /// would then change of the connection, its saved session or a browser is no longer its.
    pub(super) async fn still_current(
        &self,
        state: &Arc<State>,
        authority: &ProviderAuthority,
    ) -> Result<()> {
        ensure(!self.closed(), "verification_expired", 409)?;
        let current = self.current(authority);
        state.read(move |db| current(db)).await
    }
    /// What `still_current` asks, to ask in the same database turn as what it guards.
    pub(super) fn current(
        &self,
        authority: &ProviderAuthority,
    ) -> impl Fn(&Store) -> Result<()> + Send + 'static {
        let (dsp, provider, revision) = (self.dsp.clone(), self.provider, self.revision);
        let authority = authority.clone();
        move |db| {
            authority.check(db, &dsp, provider)?;
            let current = db.connection_revision(&dsp, provider)? == Some(revision);
            ensure(current, "connection_changed", 409)
        }
    }
    pub fn busy(&self) -> bool {
        self.status() == Status::Starting
            || self.worker.try_lock().is_err()
            || self.collecting.load(Ordering::SeqCst)
    }
    pub(super) fn lease(&self) -> Option<Arc<File>> {
        self.credential_lease
            .lock()
            .expect("credential lease")
            .clone()
    }
    pub(super) async fn close(&self) {
        *self.status.lock().expect("session status") = Status::Closed;
        self.cancel.send_replace(true);
        if let Some(worker) = self.worker.lock().await.take()
            && let Some(browser) = worker.browser()
        {
            browser.close().await;
        }
        self.leave_place();
        let _ = std::fs::remove_dir_all(&self.run);
        self.credential_lease
            .lock()
            .expect("credential lease")
            .take();
    }
    pub(crate) async fn request_guarded(
        &self,
        command: Command,
        seconds: u64,
        state: &Arc<State>,
        authority: &ProviderAuthority,
    ) -> Result<Event> {
        ensure(!self.closed(), "verification_expired", 409)?;
        let _slot = self
            .commands
            .try_acquire()
            .map_err(|_| Error::new("connection_busy", 409))?;
        let mut cancellation = self.cancel.subscribe();
        let mut worker = tokio::select! {
            _=crate::cancelled(&mut cancellation)=>return Err(Error::new("verification_expired",409)),
            lock=tokio::time::timeout(Duration::from_secs(seconds),
                self.worker.lock())=>lock.map_err(|_|Error::new("provider_timeout",504))?,
        };
        ensure(!self.closed(), "verification_expired", 409)?;
        authority
            .revalidate(state, &self.dsp, self.provider)
            .await?;
        if matches!(
            command,
            Command::Screenshot | Command::Assist { .. } | Command::CompleteAssistance
        ) {
            ensure(self.interactive(), "verification_expired", 409)?;
        }
        *self.last_used.lock().expect("browser idle clock") = std::time::Instant::now();
        let worker = worker
            .as_mut()
            .ok_or_else(|| Error::new("browser_unavailable", 409))?;
        let mut cancellation = self.cancel.subscribe();
        let answered_by = command.answered_by();
        let response = worker.request(command);
        let event = tokio::select! {
            _=cancellation.wait_for(|closed|*closed)=>Err(Error::new("verification_expired",409)),
            result=tokio::time::timeout(Duration::from_secs(seconds),response)=>result.map_err(|_|Error::new("provider_timeout",504))?,
        }?;
        ensure(answered_by(&event), "browser_protocol_failed", 502)?;
        // A provider response can arrive after a member, job or feature was
        // revoked. Refuse it before changing the shared session or returning it.
        authority
            .revalidate(state, &self.dsp, self.provider)
            .await?;
        *self.last_used.lock().expect("browser idle clock") = std::time::Instant::now();
        if event == Event::Ready {
            self.signed_in(&state.browsers)?;
            self.keep_session(&mut **worker, state, authority).await;
        }
        if event == Event::Challenge {
            self.set_status(Status::Challenge)?;
            // Another's browser works while this one waits on a person.
            self.leave_place();
        }
        Ok(event)
    }
    /// Saves the provider's session as `driver` holds it, for the next job to start from with
    /// no browser. One left unsaved only means the next job starts a browser.
    async fn keep_session(
        &self,
        driver: &mut dyn Driver,
        state: &Arc<State>,
        authority: &ProviderAuthority,
    ) {
        let Ok(Some(session)) = driver.session().await else {
            return;
        };
        let (dsp, provider, revision) = (self.dsp.clone(), self.provider, self.revision);
        let authority = authority.clone();
        let saved = state
            .write(Changes::Nothing, move |db| {
                authority.check(db, &dsp, provider)?;
                db.save_session(&dsp, provider, revision, &session)
            })
            .await;
        if let Err(error) = saved {
            crate::foundation::observability::event(
                "warn",
                "browser.session_unsaved",
                json!({"provider":provider.id(),"error":error.code}),
            );
        }
    }
    /// Waits while its start waits on the owner's verification, as the job's progress says,
    /// until it is ready and its job is one of those collecting again, failing once it closes.
    pub(crate) async fn verified(
        &self,
        state: &Arc<State>,
        job: &str,
        owner: &str,
        metrics: &crate::collection::metrics::Recorder,
    ) -> Result<()> {
        if !self.challenge() {
            return Ok(());
        }
        metrics.phase(crate::collection::metrics::Phase::Verification);
        let (id, worker) = (job.to_owned(), owner.to_owned());
        state
            .write(Changes::Nothing, move |db| {
                db.progress(
                    &id,
                    &worker,
                    5,
                    "Waiting for owner verification",
                    crate::collection::api::jobs::ActiveJobStatus::WaitingVerification,
                )
            })
            .await?;
        loop {
            ensure(!self.closed(), "verification_expired", 409)?;
            if self.ready() {
                // Not idle, however long the jobs collecting leave no room for its own.
                *self.last_used.lock().expect("browser idle clock") = std::time::Instant::now();
                let (id, worker) = (job.to_owned(), owner.to_owned());
                if state
                    .write(Changes::Nothing, move |db| db.resume_job(&id, &worker))
                    .await?
                {
                    self.retake_place(&state.browsers);
                    return Ok(());
                }
                // A job collecting may need its browser's place before there is room.
                self.leave_place();
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }
    /// The next browser's place for its collection, unless the session closes first.
    pub(super) async fn next_place(&self, browsers: &Manager) -> Result<OwnedSemaphorePermit> {
        let mut cancellation = self.cancel.subscribe();
        tokio::select! {
            _ = crate::cancelled(&mut cancellation) => Err(Error::new("job_cancelled", 409)),
            place = browsers.next_place() => place,
        }
    }
    pub async fn collect(
        self: &Arc<Self>,
        state: &Arc<State>,
        job: &str,
        owner: &str,
        metrics: &crate::collection::metrics::Recorder,
        request: &Value,
        attempt: i64,
    ) -> Result<Collected> {
        ensure(self.ready(), "verification_required", 409)?;
        ensure(
            !self.collecting.swap(true, Ordering::SeqCst),
            "connection_busy",
            409,
        )?;
        let run = Run {
            state,
            job,
            owner,
            timezone: &self.timezone,
            metrics,
            request,
            attempt,
        };
        let authority = ProviderAuthority::Job {
            id: job.into(),
            owner: owner.into(),
        };
        loop {
            match self.collect_once(&run, &authority).await {
                // A collection needed a page: the job's browser starts now, as it would have
                // with no saved session, and the collection runs again in it.
                Err(error) if error.is(crate::Code::BrowserRequired) && self.saved() => {
                    self.still_current(state, &authority).await?;
                    self.became(SavedSession::PageNeeded);
                    metrics.saved_session(SavedSession::PageNeeded);
                    metrics.phase(crate::collection::metrics::Phase::Authentication);
                    run.progress(5, "Waiting for a browser".into()).await?;
                    state.browser_for(self, &authority).await?;
                    self.verified(state, job, owner, metrics).await?;
                    metrics.phase(crate::collection::metrics::Phase::Collection);
                }
                Err(error) if error.is(crate::Code::CaptchaRequired) => {
                    return Err(state
                        .left_to_owner(&self.dsp, self.provider, self.revision)
                        .await);
                }
                collected => return collected,
            }
        }
    }
    /// One collection by its driver as it is now, its session saved once it succeeds: what
    /// its replies set is what the next job starts from.
    async fn collect_once(
        &self,
        run: &Run<'_>,
        authority: &ProviderAuthority,
    ) -> Result<Collected> {
        let mut worker = self.worker.lock().await;
        let worker = worker
            .as_mut()
            .ok_or_else(|| Error::new("browser_unavailable", 409))?;
        let mut cancellation = self.cancel.subscribe();
        let response = worker.collect(run);
        let collected = tokio::select! {
            _=cancellation.wait_for(|closed|*closed)=>Err(Error::new("job_cancelled",409)),
            result=tokio::time::timeout(LONGEST_COLLECTION,response)=>result.map_err(|_|Error::new("provider_timeout",504))?,
        };
        if collected.is_ok() {
            self.keep_session(&mut **worker, run.state, authority).await;
        }
        collected
    }
}
