//! How a session starts: with its collector's own driver, with the session a sign-in saved, or
//! with a browser that signs in.
use super::{
    Closing, Driver, Provider, ProviderAuthority, Session, admit, attempt, browseros, fixture,
};
use crate::{
    Changes, Error, Result, State,
    collection::{api::jobs::JobKind, metrics::SavedSession},
    db::{self, Store},
    ensure,
    foundation::crypto,
    tenancy::api::types::DspStatus,
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU8, Ordering},
};
use tokio::sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore, watch};
/// How long a sign-in waits for its page to be ready or to ask for a code, in seconds.
const SIGN_IN_SECONDS: u64 = 180;
impl Store {
    /// Whether a job of `kind` for the DSP starts with no browser, as
    /// `State::ensure_provider_browser` starts it: with its collector's own driver, or the
    /// session a sign-in saved.
    pub(crate) fn starts_browserless(&self, id: &str, kind: JobKind) -> Result<bool> {
        if self.config.fixture && self.config.fixture_url.is_none() {
            return Ok(true);
        }
        let (provider, collector) = (kind.provider(), kind.provider().collector());
        if collector.resumes(kind.as_str())
            && self.saved_session_path(id, provider)?.try_exists()?
        {
            return Ok(true);
        }
        let credentials = self.credentials(id, provider)?;
        Ok(collector.direct(self, id, &credentials)?.is_some())
    }
}
impl State {
    pub(crate) async fn ensure_provider_browser(
        self: &Arc<Self>,
        id: &str,
        retry: bool,
        provider: Provider,
        authority: ProviderAuthority,
    ) -> Result<Arc<Session>> {
        let dsp = id.to_owned();
        let initial_authority = authority.clone();
        let fixture = self.config.fixture && self.config.fixture_url.is_none();
        let (dsp, credentials, revision, run, profile, direct, saved) = self
            .write(Changes::Nothing, move |db| {
                initial_authority.check(db, &dsp, provider)?;
                let value = db.ensure_dsp_active(&dsp)?;
                let connection = db
                    .connection_lease(&dsp, provider)?
                    .ok_or_else(|| Error::new("connection_required", 409))?;
                ensure(connection.enabled, "connection_required", 409)?;
                let runs = db::private_dir(&db.config.environment_root().join("browser-runs"))?;
                let run = runs.join(crypto::id("run")?);
                let profile = db::private_dir(&db.area(&dsp, "state")?.join("browsers"))?
                    .join(format!("{}-browseros", provider.id()));
                let credentials = db.credentials(&dsp, provider)?;
                // The collector's own driver, when these credentials need no browser.
                let direct = provider.collector().direct(db, &dsp, &credentials)?;
                // The session a sign-in saved, for a job whose collection may read with it and
                // start no browser. An owner's retry signs in as always.
                let saved = match &initial_authority {
                    ProviderAuthority::Job { id, .. }
                        if direct.is_none()
                            && !retry
                            && !fixture
                            && provider
                                .collector()
                                .resumes(db.job_row(id, Some(&dsp))?.kind.as_str()) =>
                    {
                        db.saved_session(&dsp, provider, connection.revision)?
                    }
                    _ => None,
                };
                Ok((
                    value,
                    credentials,
                    connection.revision,
                    run,
                    profile,
                    direct,
                    saved,
                ))
            })
            .await?;
        if let Some(session) = self.browsers.get_for(id, provider) {
            ensure(
                authority.reader().is_none() && !session.closed() && !session.busy(),
                "connection_busy",
                409,
            )?;
            ensure(session.revision == revision, "connection_changed", 409)?;
            if retry {
                let result = session
                    .request_guarded(
                        json!({"action":"check","credentials":credentials}),
                        &["ready", "challenge"],
                        SIGN_IN_SECONDS,
                        self,
                        &authority,
                    )
                    .await;
                let persisted = self.browser_result(&session, &result, &authority).await;
                if result.is_err() || persisted.is_err() {
                    // An existing browser may belong to another authorized member
                    // or job. A caller losing authority must not tear it down.
                    if authority
                        .revalidate(self, &session.dsp, session.provider)
                        .await
                        .is_ok()
                    {
                        self.browsers.revoke_current(&session).await;
                    }
                }
                persisted?;
                result?;
            }
            return Ok(session);
        }
        let browserless = direct.is_some() || fixture || saved.is_some();
        // Before its sign-in is leased, which others may need while it waits.
        let place = if browserless {
            None
        } else {
            Some(self.browsers.place_to_start().await?)
        };
        let credential_lease = self
            .read({
                let dsp = id.to_owned();
                move |db| db.browser_lease(&dsp, provider)
            })
            .await?;
        let (cancel, _) = watch::channel(false);
        let session = Arc::new(Session {
            id: run.file_name().unwrap().to_string_lossy().into_owned(),
            dsp: id.into(),
            provider,
            revision,
            timezone: dsp.timezone.clone(),
            run: run.clone(),
            profile: profile.clone(),
            process_id: std::sync::atomic::AtomicU32::new(0),
            observed_pss: std::sync::atomic::AtomicU64::new(0),
            place: Mutex::new(place),
            browser_exited: AtomicBool::new(false),
            status: AtomicU8::new(0),
            worker: AsyncMutex::new(None),
            commands: Semaphore::new(32),
            cancel,
            browserless: AtomicBool::new(browserless),
            saved: Mutex::new(saved.is_some().then_some(SavedSession::Browserless)),
            started: std::time::Instant::now(),
            last_used: Mutex::new(std::time::Instant::now()),
            collecting: AtomicBool::new(authority.reader().is_some()),
            reader: authority.reader(),
            credential_lease: Mutex::new(Some(credential_lease)),
        });
        {
            let mut sessions = self
                .browsers
                .sessions
                .lock()
                .map_err(|_| Error::new("browser_unavailable", 503))?;
            ensure(
                !sessions.contains_key(&provider.key(id)),
                "connection_busy",
                409,
            )?;
            if !browserless {
                admit(&sessions)?;
            }
            sessions.insert(provider.key(id), session.clone());
        }
        // Registered, it closes unless the start ends with it ready to use: a start dropped
        // partway, as a read cut off or switched off, leaves nothing behind.
        let mut starting = Closing::new(self, session.clone());
        // What a driver without a browser is about to ask, each still waiting.
        let asking = direct.as_ref().map(|driver| driver.checks());
        let command = self.start_command(&credentials, &session.timezone, retry);
        let start = async {
            let mut worker = session.worker.lock().await;
            ensure(!session.closed(), "verification_expired", 409)?;
            let dsp = id.to_owned();
            let launch_authority = authority.clone();
            self.write(
                Changes::Domain(dsp.clone(), crate::server::cache::DataDomain::TENANT),
                move |db| {
                    launch_authority.check(db, &dsp, provider)?;
                    let tenant = db.find_dsp(&dsp)?;
                    ensure(tenant.status == DspStatus::Active, "dsp_unavailable", 409)?;
                    let connection = db
                        .connection_lease(&dsp, provider)?
                        .ok_or_else(|| Error::new("connection_required", 409))?;
                    let current = connection.enabled && connection.revision == revision;
                    ensure(current, "connection_changed", 409)?;
                    db.connection_state(&dsp, provider, revision, "signing_in", None)?;
                    match &asking {
                        Some(checks) => db.connection_checks(&dsp, provider, revision, checks),
                        None => Ok(()),
                    }
                },
            )
            .await?;
            ensure(!session.closed(), "verification_expired", 409)?;
            db::private_dir(&run)?;
            if let Some(driver) = direct {
                *worker = Some(driver);
            } else if fixture {
                db::private_dir(&profile)?;
                *worker = Some(Box::new(fixture::Driver::new(provider)));
            } else {
                db::private_dir(&profile)?;
                attempt::preflight(&profile, provider.id(), retry)?;
                *worker = Some(match saved {
                    Some(saved) => {
                        provider
                            .collector()
                            .resumed(saved, &profile, self.config.fixture_url.as_deref())
                            .await?
                    }
                    None => self.browser_driver(&session).await?,
                });
            }
            drop(worker);
            let started = session
                .request_guarded(
                    command.clone(),
                    &["ready", "challenge"],
                    SIGN_IN_SECONDS,
                    self,
                    &authority,
                )
                .await;
            match started {
                Err(error) if error.is(crate::Code::BrowserRequired) && session.saved() => {
                    self.refused(&session, &authority, retry).await?;
                    session
                        .request_guarded(
                            command,
                            &["ready", "challenge"],
                            SIGN_IN_SECONDS,
                            self,
                            &authority,
                        )
                        .await
                }
                started => started,
            }
        }
        .await;
        let persisted = self.browser_result(&session, &start, &authority).await;
        if start.is_err() || persisted.is_err() {
            starting.close().await;
        }
        persisted?;
        start?;
        Ok(starting.keep())
    }
    /// What a start asks of a session's driver.
    fn start_command(&self, credentials: &Value, timezone: &str, retry: bool) -> Value {
        json!({"action":"start","credentials":credentials,"timezone":timezone,
            "ownerRetry":retry,"fixtureUrl":self.config.fixture_url})
    }
    /// A browser for `session`, started from its profile, and its collector's driver on it.
    async fn browser_driver(self: &Arc<Self>, session: &Session) -> Result<Box<dyn Driver>> {
        let provider = session.provider;
        let policy = if let Some(value) = &self.config.fixture_url {
            browseros::NetworkPolicy::Fixture(
                std::num::NonZeroU16::new(
                    url::Url::parse(value)
                        .expect("validated fixture URL")
                        .port()
                        .unwrap(),
                )
                .unwrap(),
            )
        } else {
            provider.collector().network()
        };
        let runtime = self.browsers.runtime(&self.config)?;
        let browser = runtime
            .start(&session.profile, browseros::Mode::Windowed, policy)
            .await?;
        session
            .process_id
            .store(browser.process_id(), Ordering::Release);
        match provider
            .collector()
            .driver(
                browser.clone(),
                &session.profile,
                self.config.fixture_url.as_deref(),
            )
            .await
        {
            Ok(driver) => Ok(driver),
            Err(error) => {
                browser.close().await;
                Err(error)
            }
        }
    }
    /// The provider no longer accepts the session a sign-in saved, which `session` started
    /// from: it goes, and the session's browser starts, to sign in as with none. Unless the
    /// session is no longer current: then neither, nor one saved since under another revision.
    pub(super) async fn refused(
        self: &Arc<Self>,
        session: &Arc<Session>,
        authority: &ProviderAuthority,
        retry: bool,
    ) -> Result<()> {
        ensure(!session.closed(), "verification_expired", 409)?;
        // The session goes only while the job is still current, asked in the same turn.
        let current = session.current(authority);
        let (dsp, provider, revision) = (session.dsp.clone(), session.provider, session.revision);
        self.write(Changes::Nothing, move |db| {
            current(db)?;
            db.discard_session_at(&dsp, provider, revision)
        })
        .await?;
        session.became(SavedSession::Refused);
        let place = self.browsers.place()?;
        self.launch(session, place, authority, retry).await
    }
    /// Starts the browser of a session that read with the session a sign-in saved until now,
    /// in the `place` it was given, from its profile, its driver in place of the one it read
    /// with.
    async fn launch(
        self: &Arc<Self>,
        session: &Arc<Session>,
        place: OwnedSemaphorePermit,
        authority: &ProviderAuthority,
        retry: bool,
    ) -> Result<()> {
        {
            let sessions = self
                .browsers
                .sessions
                .lock()
                .map_err(|_| Error::new("browser_unavailable", 503))?;
            admit(&sessions)?;
            session.hold_place(Some(place));
            session.browserless.store(false, Ordering::Release);
        }
        attempt::preflight(&session.profile, session.provider.id(), retry)?;
        let mut worker = session.worker.lock().await;
        // What it waited on may have outlasted the job: asked once more, just before the
        // browser starts from the profile.
        session.still_current(self, authority).await?;
        *worker = Some(self.browser_driver(session).await?);
        Ok(())
    }
    /// Starts the browser of a job's `session` that read with the session a sign-in saved,
    /// once a collection needs a page, and signs it in as a job's start does. It waits for a
    /// place where it is, ahead of any browser asked for since: back in the queue, the job
    /// would only read as far as that page again.
    pub(crate) async fn browser_for(
        self: &Arc<Self>,
        session: &Arc<Session>,
        authority: &ProviderAuthority,
    ) -> Result<()> {
        let place = session.next_place(&self.browsers).await?;
        let started = async {
            self.launch(session, place, authority, false).await?;
            let (dsp, provider, check) = (session.dsp.clone(), session.provider, authority.clone());
            let credentials = self
                .read(move |db| {
                    check.check(db, &dsp, provider)?;
                    db.credentials(&dsp, provider)
                })
                .await?;
            let command = self.start_command(&credentials, &session.timezone, false);
            session
                .request_guarded(
                    command,
                    &["ready", "challenge"],
                    SIGN_IN_SECONDS,
                    self,
                    authority,
                )
                .await
        }
        .await;
        // Memory admits no browser: the job goes back to wait for one, so its session
        // goes too, rather than stay busy where the job's next start would find it.
        if let Err(error) = &started
            && error.is_any(crate::Code::ADMISSION_BUSY)
        {
            self.browsers.revoke_current(session).await;
            return started.map(drop);
        }
        let persisted = self.browser_result(session, &started, authority).await;
        persisted?;
        started.map(drop)
    }
    pub(crate) async fn browser_result(
        self: &Arc<Self>,
        session: &Arc<Session>,
        result: &Result<Value>,
        authority: &ProviderAuthority,
    ) -> Result<()> {
        let dsp = session.dsp.clone();
        let revision = session.revision;
        let provider = session.provider;
        let recoverable = result
            .as_ref()
            .is_err_and(|e| e.is_any(crate::Code::RECOVERABLE));
        let status = if result.is_ok() || recoverable {
            if session.ready() {
                "ready"
            } else {
                "needs_verification"
            }
        } else {
            "error"
        };
        let error = if recoverable {
            None
        } else {
            result.as_ref().err().map(|e| e.code.clone())
        };
        // What a driver without a browser found, line by line. One busy collecting is not
        // waited for: its connection was checked before it began.
        let checks = match session.worker.try_lock() {
            Ok(worker) => worker.as_ref().map(|driver| driver.checks()),
            Err(_) => None,
        }
        .filter(|checks| !checks.is_empty());
        let authority = authority.clone();
        self.write(
            Changes::Domain(dsp.clone(), crate::server::cache::DataDomain::TENANT),
            move |db| {
                authority.check(db, &dsp, provider)?;
                db.connection_state(&dsp, provider, revision, status, error.as_deref())?;
                match &checks {
                    Some(checks) => db.connection_checks(&dsp, provider, revision, checks),
                    None => Ok(()),
                }
            },
        )
        .await
    }
}
