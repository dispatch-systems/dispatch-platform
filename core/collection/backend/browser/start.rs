//! How a session starts: with its collector's own driver, with the session a sign-in saved, or
//! with a browser that signs in.
use super::{
    Closing, Command, Driver, Event, Provider, ProviderAuthority, Session, admit, attempt,
    browseros, fixture, http::SignedIn,
};
use crate::{
    Changes, Error, Result, State,
    collection::{api::jobs::JobKind, metrics::SavedSession},
    db::{self, Store},
    ensure,
    foundation::crypto,
    tenancy::api::types::DspStatus,
};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};
use tokio::sync::OwnedSemaphorePermit;
/// How long a sign-in waits for its page to be ready or to ask for a code, in seconds.
const SIGN_IN_SECONDS: u64 = 180;
/// How a session starts. `S` is what its caller takes of the session a sign-in saved.
enum Start<S> {
    /// With its collector's own driver, as its credentials need no browser.
    Direct(Box<dyn Driver>),
    /// In fixture mode, with no provider.
    Fixture,
    /// Reading with the session a sign-in saved, until it needs a browser.
    Saved(S),
    Browser,
}
impl<S> Start<S> {
    fn browserless(&self) -> bool {
        !matches!(self, Self::Browser)
    }
}
/// What a session is made from, read in one database turn.
pub(super) struct Prepared {
    pub(super) dsp: String,
    pub(super) provider: Provider,
    pub(super) revision: i64,
    pub(super) timezone: String,
    pub(super) run: PathBuf,
    pub(super) profile: PathBuf,
    credentials: Value,
    start: Start<SignedIn>,
}
impl Prepared {
    pub(super) fn browserless(&self) -> bool {
        self.start.browserless()
    }
    pub(super) fn saved(&self) -> Option<SavedSession> {
        matches!(self.start, Start::Saved(_)).then_some(SavedSession::Browserless)
    }
}
impl Store {
    /// How a session for the DSP starts with these `credentials`: `saved` looks for the session
    /// a sign-in saved, asked only when a job of `kind` may read with one.
    fn session_start<S>(
        &self,
        dsp: &str,
        provider: Provider,
        credentials: &Value,
        kind: Option<JobKind>,
        saved: impl FnOnce() -> Result<Option<S>>,
    ) -> Result<Start<S>> {
        let collector = provider.collector();
        if let Some(driver) = collector.direct(self, dsp, credentials)? {
            return Ok(Start::Direct(driver));
        }
        if self.config.fixture && self.config.fixture_url.is_none() {
            return Ok(Start::Fixture);
        }
        let resumes = kind.is_some_and(|kind| collector.resumes(kind.as_str()));
        let saved = if resumes { saved()? } else { None };
        Ok(saved.map_or(Start::Browser, Start::Saved))
    }
    /// Whether a job of `kind` for the DSP starts with no browser, as its own start would find.
    pub(crate) fn starts_browserless(&self, id: &str, kind: JobKind) -> Result<bool> {
        let provider = kind.provider();
        let credentials = self.credentials(id, provider)?;
        let start = self.session_start(id, provider, &credentials, Some(kind), || {
            let revision = self
                .connection_revision(id, provider)?
                .ok_or_else(|| Error::new("connection_required", 409))?;
            Ok(self.opens_session(id, provider, revision)?.then_some(()))
        })?;
        Ok(start.browserless())
    }
}
impl State {
    /// The DSP's session with `provider`, signed in or waiting on a person to finish: the one
    /// open, checked again on an owner's `retry`, or one started now.
    pub(crate) async fn ensure_provider_browser(
        self: &Arc<Self>,
        id: &str,
        retry: bool,
        provider: Provider,
        authority: ProviderAuthority,
    ) -> Result<Arc<Session>> {
        let prepared = self
            .prepare_session(id, provider, &authority, retry)
            .await?;
        if let Some(session) = self.browsers.get_for(id, provider) {
            ensure(
                authority.reader().is_none() && !session.closed() && !session.busy(),
                "connection_busy",
                409,
            )?;
            let current = session.revision == prepared.revision;
            ensure(current, "connection_changed", 409)?;
            if retry {
                self.recheck_session(&session, &prepared.credentials, &authority)
                    .await?;
            }
            return Ok(session);
        }
        // Before its sign-in is leased, which others may need while it waits.
        let place = if prepared.browserless() {
            None
        } else {
            Some(self.browsers.place_to_start().await?)
        };
        let dsp = id.to_owned();
        let lease = self
            .read(move |db| db.browser_lease(&dsp, provider))
            .await?;
        let session = Arc::new(Session::new(&prepared, place, lease, authority.reader()));
        self.browsers.register(&session)?;
        // Registered, it closes unless the start ends with it ready to use: a start dropped
        // partway, as a read cut off or a page that closed, leaves nothing behind.
        let mut starting = Closing::new(self, session.clone());
        let started = self
            .begin_session(&session, prepared, &authority, retry)
            .await;
        let persisted = self.browser_result(&session, &started, &authority).await;
        if started.is_err() || persisted.is_err() {
            starting.close().await;
        }
        persisted?;
        started?;
        Ok(starting.keep())
    }
    async fn prepare_session(
        self: &Arc<Self>,
        id: &str,
        provider: Provider,
        authority: &ProviderAuthority,
        retry: bool,
    ) -> Result<Prepared> {
        let (dsp, authority) = (id.to_owned(), authority.clone());
        self.write(Changes::Nothing, move |db| {
            authority.check(db, &dsp, provider)?;
            let timezone = db.ensure_dsp_active(&dsp)?.timezone;
            let connection = db
                .connection_lease(&dsp, provider)?
                .ok_or_else(|| Error::new("connection_required", 409))?;
            ensure(connection.enabled, "connection_required", 409)?;
            let revision = connection.revision;
            let runs = db::private_dir(&db.config.environment_root().join("browser-runs"))?;
            let run = runs.join(crypto::id("run")?);
            let profile = db::private_dir(&db.area(&dsp, "state")?.join("browsers"))?
                .join(format!("{}-browseros", provider.id()));
            let credentials = db.credentials(&dsp, provider)?;
            // Only a job reads with a saved session. An owner's retry signs in as always.
            let kind = match &authority {
                ProviderAuthority::Job { id, .. } if !retry => {
                    Some(db.job_row(id, Some(&dsp))?.kind)
                }
                _ => None,
            };
            let start = db.session_start(&dsp, provider, &credentials, kind, || {
                db.saved_session(&dsp, provider, revision)
            })?;
            Ok(Prepared {
                dsp,
                provider,
                revision,
                timezone,
                run,
                profile,
                credentials,
                start,
            })
        })
        .await
    }
    /// Has an open session's driver check that it's still signed in, as its owner asked.
    async fn recheck_session(
        self: &Arc<Self>,
        session: &Arc<Session>,
        credentials: &Value,
        authority: &ProviderAuthority,
    ) -> Result<()> {
        let result = session
            .request_guarded(
                Command::Check {
                    credentials: credentials.clone(),
                },
                SIGN_IN_SECONDS,
                self,
                authority,
            )
            .await;
        let persisted = self.browser_result(session, &result, authority).await;
        if result.is_err() || persisted.is_err() {
            // An existing browser may belong to another authorized member
            // or job. A caller losing authority must not tear it down.
            if authority
                .revalidate(self, &session.dsp, session.provider)
                .await
                .is_ok()
            {
                self.browsers.revoke_current(session).await;
            }
        }
        persisted?;
        result.map(drop)
    }
    /// Gives a registered `session` the driver it was prepared with, and signs it in.
    async fn begin_session(
        self: &Arc<Self>,
        session: &Arc<Session>,
        prepared: Prepared,
        authority: &ProviderAuthority,
        retry: bool,
    ) -> Result<Event> {
        let Prepared {
            credentials, start, ..
        } = prepared;
        // What a driver without a browser is about to ask, each still waiting.
        let asking = match &start {
            Start::Direct(driver) => Some(driver.checks()),
            _ => None,
        };
        let mut worker = session.worker.lock().await;
        let (dsp, provider, revision) = (session.dsp.clone(), session.provider, session.revision);
        let launch_authority = authority.clone();
        let (begun, lease) = (session.clone(), session.lease());
        self.write(
            Changes::Domain(dsp.clone(), crate::server::cache::DataDomain::TENANT),
            move |db| {
                // Asked in this turn, so one cut off as it waited for it begins nothing after.
                ensure(!begun.closed(), "verification_expired", 409)?;
                launch_authority.check(db, &dsp, provider)?;
                let tenant = db.find_dsp(&dsp)?;
                ensure(tenant.status == DspStatus::Active, "dsp_unavailable", 409)?;
                let connection = db
                    .connection_lease(&dsp, provider)?
                    .ok_or_else(|| Error::new("connection_required", 409))?;
                let current = connection.enabled && connection.revision == revision;
                ensure(current, "connection_changed", 409)?;
                let said = db.sign_in_begins(&dsp, provider, revision, asking.as_deref())?;
                *begun.said.lock().expect("connection said") = Some((said, lease));
                Ok(())
            },
        )
        .await?;
        ensure(!session.closed(), "verification_expired", 409)?;
        db::private_dir(&session.run)?;
        *worker = Some(self.starting_driver(session, start, retry).await?);
        drop(worker);
        match self
            .sign_in_session(session, &credentials, authority, retry)
            .await
        {
            Err(error) if error.is(crate::Code::BrowserRequired) && session.saved() => {
                self.refused(session, authority, retry).await?;
                self.sign_in_session(session, &credentials, authority, retry)
                    .await
            }
            started => started,
        }
    }
    /// The driver a session begins with.
    async fn starting_driver(
        self: &Arc<Self>,
        session: &Session,
        start: Start<SignedIn>,
        retry: bool,
    ) -> Result<Box<dyn Driver>> {
        let (provider, profile) = (session.provider, &session.profile);
        if let Start::Direct(driver) = start {
            return Ok(driver);
        }
        db::private_dir(profile)?;
        if let Start::Fixture = start {
            return Ok(Box::new(fixture::Driver::new(provider)));
        }
        attempt::preflight(profile, provider.id(), retry)?;
        if let Start::Saved(saved) = start {
            let fixture = self.config.fixture_url.as_deref();
            return provider.collector().resumed(saved, profile, fixture).await;
        }
        self.browser_driver(session).await
    }
    /// Has a session's driver sign in, until it's ready or asks for a code.
    async fn sign_in_session(
        self: &Arc<Self>,
        session: &Session,
        credentials: &Value,
        authority: &ProviderAuthority,
        retry: bool,
    ) -> Result<Event> {
        let command = Command::Start {
            credentials: credentials.clone(),
            owner_retry: retry,
        };
        session
            .request_guarded(command, SIGN_IN_SECONDS, self, authority)
            .await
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
            session.hold_place(place);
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
            self.sign_in_session(session, &credentials, authority, false)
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
        result: &Result<Event>,
        authority: &ProviderAuthority,
    ) -> Result<()> {
        let dsp = session.dsp.clone();
        let revision = session.revision;
        let provider = session.provider;
        if let Err(error) = result
            && error.is(crate::Code::CaptchaRequired)
        {
            return Err(self.left_to_owner(&dsp, provider, revision).await);
        }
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
        let (authority, ended) = (authority.clone(), session.clone());
        self.write(
            Changes::Domain(dsp.clone(), crate::server::cache::DataDomain::TENANT),
            move |db| {
                authority.check(db, &dsp, provider)?;
                // Closed meanwhile, it has no browser left for a person to finish it in.
                let waits = status == "needs_verification";
                ensure(!waits || !ended.closed(), "verification_expired", 409)?;
                db.connection_state(&dsp, provider, revision, status, error.as_deref())?;
                ended.said.lock().expect("connection said").take();
                match &checks {
                    Some(checks) => db.connection_checks(&dsp, provider, revision, checks),
                    None => Ok(()),
                }
            },
        )
        .await
    }
}
