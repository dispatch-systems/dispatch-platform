mod admission;
pub mod attempt;
mod authority;
pub mod browseros;
mod driver;
pub mod egress;
mod fixture;
pub mod http;
pub mod page;
mod saved;
mod session;
mod start;
pub use crate::collection::registry::Provider;
use crate::{
    Changes, Code, Error, Result, State,
    accounts::Context,
    collection::{api::types::Connection, readers::turn::admitted},
    db::{self, Store},
    ensure,
    foundation::observability,
    server::cache::DataDomain,
};
pub(crate) use authority::ProviderAuthority;
pub use driver::{Collected, Command, Driver, Event, Pending, Run};
use serde_json::json;
pub use session::Session;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::Ordering},
    time::Duration,
};
use tokio::{
    sync::{Mutex as AsyncMutex, OwnedSemaphorePermit, Semaphore},
    task::JoinHandle,
};
/// The longest a collection runs: its collect, its session and its browser each end by then.
const LONGEST_COLLECTION: Duration = Duration::from_secs(1800);
pub struct Manager {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    /// The places of the browsers at work at once (`Config::browser_capacity`): a session holds
    /// one while its browser runs, but as that waits on a person.
    places: Arc<Semaphore>,
    operations: Mutex<HashMap<String, std::sync::Weak<AsyncMutex<()>>>>,
    runtime: Mutex<Option<Arc<browseros::Runtime>>>,
    /// Live readers' browsers closing on tasks of their own (`State::close_reader_browsers`),
    /// which the manager's own close waits for.
    closing: Mutex<tokio::task::JoinSet<()>>,
}
impl Manager {
    /// A server's browsers, `capacity` of them at work at once.
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            sessions: Mutex::default(),
            places: Arc::new(Semaphore::new(capacity)),
            operations: Mutex::default(),
            runtime: Mutex::default(),
            closing: Mutex::default(),
        }
    }
    fn runtime(
        &self,
        config: &crate::foundation::config::Config,
    ) -> Result<Arc<browseros::Runtime>> {
        let mut current = self
            .runtime
            .lock()
            .map_err(|_| Error::new("browser_unavailable", 503))?;
        if let Some(runtime) = current.as_ref() {
            return Ok(runtime.clone());
        }
        let runtime = Arc::new(browseros::Runtime::new(
            &config.browseros,
            &config.sandbox,
            &std::env::current_exe()?,
            &config.environment_root().join("browser-runs"),
            crate::foundation::config::MAX_BROWSERS,
        )?);
        *current = Some(runtime.clone());
        Ok(runtime)
    }
    pub fn operation(&self, id: &str) -> Result<tokio::sync::OwnedMutexGuard<()>> {
        let lock = {
            let mut operations = self
                .operations
                .lock()
                .map_err(|_| Error::new("browser_unavailable", 503))?;
            operations.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = operations.get(id).and_then(std::sync::Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(AsyncMutex::new(()));
                operations.insert(id.into(), Arc::downgrade(&lock));
                lock
            }
        };
        lock.try_lock_owned()
            .map_err(|_| Error::new("connection_busy", 409))
    }
    /// Adds `session`, unless the DSP has one for its provider or memory admits no browser it
    /// needs.
    fn register(&self, session: &Arc<Session>) -> Result<()> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| Error::new("browser_unavailable", 503))?;
        let key = session.provider.key(&session.dsp);
        ensure(!sessions.contains_key(&key), "connection_busy", 409)?;
        if !session.browserless() {
            admit(&sessions)?;
        }
        sessions.insert(key, session.clone());
        Ok(())
    }
    pub async fn revoke_current(&self, session: &Arc<Session>) {
        let removed = {
            let mut sessions = self.sessions.lock().expect("browser registry");
            if sessions
                .get(&session.provider.key(&session.dsp))
                .is_some_and(|current| Arc::ptr_eq(current, session))
            {
                sessions.remove(&session.provider.key(&session.dsp))
            } else {
                None
            }
        };
        if let Some(session) = removed {
            session.close().await;
        }
    }
    /// Closes a job's browser once the job ends: the DSP's for `provider` at the job's
    /// revision, unless a live reader opened it since.
    pub async fn revoke_provider_revision(&self, id: &str, revision: i64, provider: Provider) {
        if let Some(session) = self.get_for(id, provider)
            && session.revision == revision
            && session.reader.is_none()
        {
            self.revoke_current(&session).await;
        }
    }

    /// Closes the DSP's browsers that the live reader `reader` opened.
    async fn revoke_reader(&self, id: &str, reader: &str) {
        let opened: Vec<Arc<Session>> = self
            .sessions
            .lock()
            .map(|sessions| {
                sessions
                    .values()
                    .filter(|session| session.dsp == id && session.reader == Some(reader))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        for session in opened {
            self.revoke_current(&session).await;
        }
    }
    pub fn get_for(&self, id: &str, provider: Provider) -> Option<Arc<Session>> {
        self.sessions.lock().ok()?.get(&provider.key(id)).cloned()
    }
    pub fn admission(&self) -> admission::Admission {
        let sessions = self.sessions.lock().expect("browser registry");
        admission::Admission::new(
            admission::available(),
            sessions.values().filter_map(|session| session.resident()),
        )
    }
    pub fn active(&self) -> usize {
        self.sessions.lock().map(|s| s.len()).unwrap_or(0)
    }
    /// How many of its sessions have a browser running.
    pub fn running(&self) -> usize {
        let sessions = self.sessions.lock().expect("browser registry");
        sessions.values().filter(|s| s.resident().is_some()).count()
    }
    /// Whether a session is open under `key`, a DSP and provider as `Provider::key` names them.
    pub(crate) fn holds(&self, key: &str) -> bool {
        let sessions = self.sessions.lock().expect("browser registry");
        sessions.contains_key(key)
    }
    /// How many more browsers may be at work now.
    pub(crate) fn places(&self) -> usize {
        self.places.available_permits()
    }
    /// A place for one more browser, when one is free and no session waits for it.
    fn place(&self) -> Result<OwnedSemaphorePermit> {
        let place = self.places.clone().try_acquire_owned();
        place.map_err(|_| Error::new("browser_capacity_busy", 429))
    }
    /// The next place that comes free, in the order they were asked for.
    async fn next_place(&self) -> Result<OwnedSemaphorePermit> {
        let place = self.places.clone().acquire_owned().await;
        place.map_err(|_| Error::new("browser_unavailable", 503))
    }
    /// A place for a browser about to start: with none free, a live read waits for the next as
    /// it did for its turn, as those reading at once may each need one, and any other start is
    /// turned away.
    async fn place_to_start(&self) -> Result<OwnedSemaphorePermit> {
        match self.place() {
            Ok(place) => Ok(place),
            busy => admitted(self.next_place()).await.unwrap_or(busy),
        }
    }
    pub async fn revoke(&self, id: &str) {
        for provider in Provider::all() {
            self.revoke_for(id, provider).await;
        }
    }
    pub async fn revoke_for(&self, id: &str, provider: Provider) {
        let session = self
            .sessions
            .lock()
            .ok()
            .and_then(|mut s| s.remove(&provider.key(id)));
        if let Some(session) = session {
            session.close().await;
        }
    }
    pub async fn close(&self) {
        let sessions = self
            .sessions
            .lock()
            .map(|mut s| s.drain().map(|(_, s)| s).collect::<Vec<_>>())
            .unwrap_or_default();
        for s in sessions {
            s.close().await;
        }
        let mut closing = std::mem::take(&mut *self.closing.lock().expect("browser registry"));
        while closing.join_next().await.is_some() {}
    }
}
/// Whether a browser may start beside those `sessions` hold, with the memory each needs.
fn admit(sessions: &HashMap<String, Arc<Session>>) -> Result<()> {
    let admission = admission::Admission::new(
        admission::available(),
        sessions.values().filter_map(|s| s.resident()),
    );
    ensure(admission.can_start, "browser_memory_busy", 503)
}
/// A browser session that closes when dropped, unless kept: one a start registered until
/// it's done, or a live reader's until its hook is done with it. A connection left saying that it's
/// signing in, as when the page that asked for it closed, then says what it did before.
struct Closing {
    state: Arc<State>,
    session: Option<Arc<Session>>,
}
impl Closing {
    fn new(state: &Arc<State>, session: Arc<Session>) -> Self {
        Self {
            state: state.clone(),
            session: Some(session),
        }
    }
    fn session(&self) -> &Arc<Session> {
        self.session.as_ref().expect("open until it closes")
    }
    fn keep(mut self) -> Arc<Session> {
        self.session.take().expect("open until it closes")
    }
    /// Lets its session go, on a task of its own: a caller cut off as it waits for that leaves
    /// none of it undone.
    fn let_go(&mut self) -> Option<JoinHandle<()>> {
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let (state, session) = (self.state.clone(), self.session.take()?);
        Some(runtime.spawn(async move { state.let_go(session).await }))
    }
    async fn close(&mut self) {
        if let Some(closing) = self.let_go() {
            let _ = closing.await;
        }
    }
}
impl Drop for Closing {
    fn drop(&mut self) {
        drop(self.let_go());
    }
}

/// A DSP's browser for a provider that a live reader's hook opened outside a job
/// (`readers::Reading::browser`), signed in and its alone: closed when dropped, and as the
/// reader stops for the DSP.
pub struct ProviderBrowser(Closing);
impl ProviderBrowser {
    pub(crate) async fn open(
        state: &Arc<State>,
        dsp: &str,
        provider: Provider,
        reader: &'static str,
        feature: &'static str,
    ) -> Result<Self> {
        let authority = ProviderAuthority::Reader { reader, feature };
        let session = state
            .ensure_provider_browser(dsp, false, provider, authority)
            .await?;
        let browser = Self(Closing::new(state, session));
        // Nobody is there to finish signing in: it closes rather than wait for the owner.
        ensure(browser.0.session().ready(), "verification_required", 409)?;
        Ok(browser)
    }
    /// The browser, signed in, for what the hook takes from it: none in fixture mode, where
    /// no browser runs, and once it's closed.
    pub async fn browser(&self) -> Option<browseros::Session> {
        let worker = self.0.session().worker.lock().await;
        worker.as_ref().and_then(|driver| driver.browser().cloned())
    }
    /// Closes it, as a job's closes once it ends.
    pub async fn close(mut self) {
        self.0.close().await;
    }
}

impl Store {
    /// Leaves the DSP's connection to `provider` to its owner, while `revision` is still its
    /// enabled one: the session the provider stopped at goes, and nothing by itself starts
    /// another, or changes the connection, until they sign in (`ProviderAuthority::check`).
    fn leave_to_owner(&self, dsp: &str, provider: Provider, revision: i64) -> Result<()> {
        if self.connection_revision(dsp, provider)? != Some(revision) {
            return Ok(());
        }
        self.discard_session(dsp, provider)?;
        let error = Code::CaptchaRequired.as_str();
        self.connection_state(dsp, provider, revision, "error", Some(error))?;
        // A live reader's own session goes now: held until they sign in, it would be read with.
        self.readers_moved();
        Ok(())
    }
    /// Credential changes reset only this collector's sessions, the one a sign-in saved with
    /// them. Call after its browser worker closes; other collectors' profiles must survive
    /// unchanged.
    pub fn clear_collector_browser_state(&self, id: &str, provider: Provider) -> Result<()> {
        let browsers = self.area(id, "state")?.join("browsers");
        if !browsers.try_exists()? {
            return Ok(());
        }
        self.discard_session(id, provider)?;
        db::private_dir(&browsers)?;
        for entry in provider.collector().browser_entries() {
            let path = browsers.join(entry);
            match std::fs::symlink_metadata(&path) {
                Ok(stat) if stat.is_dir() => {
                    db::private_dir(&path)?;
                    std::fs::remove_dir_all(path)?;
                }
                Ok(_) => {
                    db::private_file(&path, false)?;
                    std::fs::remove_file(path)?;
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error.into()),
            }
        }
        Ok(())
    }
}
impl State {
    /// What a read or a sign-in ends with once `provider` asked it for a person
    /// (`captcha_required`), which nothing here answers: the DSP's connection is left to its
    /// owner, at the `revision` it was asked under.
    pub async fn left_to_owner(
        self: &Arc<Self>,
        dsp: &str,
        provider: Provider,
        revision: i64,
    ) -> Error {
        observability::event(
            "warn",
            "connection.left_to_owner",
            json!({"provider":provider.id(),"dspId":dsp}),
        );
        let id = dsp.to_owned();
        let left = self
            .write(Changes::Domain(id.clone(), DataDomain::TENANT), move |db| {
                db.leave_to_owner(&id, provider, revision)
            })
            .await;
        match left {
            Ok(()) => Error::new(Code::CaptchaRequired, 409),
            Err(error) => error,
        }
    }
    /// Closes `session`, then undoes what a sign-in of its that was cut off left its connection
    /// saying. Closed first: what the sign-in still had waiting for its turn writes nothing then.
    /// Its lease is held until the connection is put right, so no newer sign-in is undone.
    async fn let_go(self: &Arc<Self>, session: Arc<Session>) {
        self.browsers.revoke_current(&session).await;
        let state = self.clone();
        let undone = self.write(Changes::Nothing, move |db| {
            let Some((said, _lease)) = session.said.lock().expect("connection said").take() else {
                return Ok(());
            };
            state.changed_in(Some(&session.dsp), DataDomain::TENANT);
            db.sign_in_cut_off(&session.dsp, session.provider, session.revision, &said)
        });
        let _ = undone.await;
    }
    /// Closes the DSP's browsers that the live reader `reader` opened, as it stops reading
    /// there, on a task of its own: what a hook still holds of one fails from then on, and the
    /// caller waits on none of them, as one still starting would keep it waiting.
    pub(crate) fn close_reader_browsers(self: &Arc<Self>, dsp: &str, reader: &'static str) {
        let (state, dsp) = (self.clone(), dsp.to_owned());
        let mut closing = self.browsers.closing.lock().expect("browser registry");
        while closing.try_join_next().is_some() {}
        closing.spawn(async move { state.browsers.revoke_reader(&dsp, reader).await });
    }
    pub async fn expire_browsers(self: &Arc<Self>) {
        let ids = self
            .browsers
            .sessions
            .lock()
            .map(|s| {
                s.values()
                    .filter(|s| {
                        s.closed()
                            || (s.ready()
                                && !s.busy()
                                && s.last_used
                                    .lock()
                                    .is_ok_and(|time| time.elapsed() > Duration::from_secs(60)))
                            || s.started.elapsed()
                                > if s.collecting.load(Ordering::SeqCst) {
                                    LONGEST_COLLECTION
                                } else {
                                    Duration::from_secs(600)
                                }
                    })
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for session in ids {
            let expired = !session.ready();
            self.browsers.revoke_current(&session).await;
            if expired {
                let id = session.dsp.clone();
                let revision = session.revision;
                let provider = session.provider;
                let _ = self
                    .write(
                        Changes::Domain(session.dsp.clone(), DataDomain::TENANT),
                        move |db| db.expire_sign_in(&id, provider, revision),
                    )
                    .await;
            }
        }
    }
    pub(crate) async fn connection(
        self: &Arc<Self>,
        context: &Context,
        provider: Provider,
    ) -> Result<Connection> {
        let authority = ProviderAuthority::Member(Box::new(context.clone()));
        let dsp = context.dsp.id.clone();
        let session = self.browsers.get_for(&dsp, provider);
        self.read(move |db| {
            authority.check(db, &dsp, provider)?;
            let mut value = db.connection_for(&dsp, provider)?;
            if let Some(session) = session
                && session.interactive()
            {
                value.verification_session_id = Some(session.id.clone());
            }
            Ok(value)
        })
        .await
    }
}

#[cfg(test)]
#[path = "../../tests/backend/browser/sessions.rs"]
mod tests;
