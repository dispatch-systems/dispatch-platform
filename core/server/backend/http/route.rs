//! How an endpoint is registered. Every helper takes the access the route
//! requires, so a route cannot exist without one, and hands the handler only
//! what that access produced.
use super::{
    frame::Frame,
    input::{self, Input, Reply},
    middleware,
    upload::{UPLOAD_LIMIT, Upload},
};
use crate::{
    Changes, Error, Result, State,
    accounts::{Auth, Context},
    db::Store,
    ensure,
    foundation::{config::Site, crypto, observability::RequestTrace},
    manifest::registry,
    server::cache::DataDomain,
};
use axum::{
    body::{Body, HttpBody},
    extract::Request,
    http::{Extensions, Method},
    response::{IntoResponse, Response},
};
use std::{future::Future, pin::Pin, sync::Arc};

/// Who may call a route, as listed in the route inventory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// Anyone, signed in or not.
    Public,
    /// Any signed-in user.
    Session,
    /// A signed-in platform owner.
    PlatformOwner,
    /// A member looking at a DSP through a role holding one of the `|`-separated permissions.
    Dsp(&'static str),
    /// An outside agent signed in with its own credentials, never a browser session, as the
    /// agents' piece (`manifest::Agents`) signs it in: what it is allowed, in that piece's
    /// words.
    Agent(&'static str),
}

/// The access a route is registered with. Authorizing yields what the handler works with.
pub trait Grant: Copy + Send + Sync + 'static {
    type Who: Send + 'static;
    fn access(self) -> Access;
    /// Runs inside the same database closure as the handler's own work, so the
    /// check and what it guards are one step under the platform lock.
    fn authorize(self, db: &Store, input: &Input) -> Result<Self::Who>;
    /// Then counts the call against what the caller may do in memory, such as an agent
    /// key's calls a minute. Most callers have nothing to count.
    fn admit(self, _state: &State, _who: &Self::Who) -> Result<()> {
        Ok(())
    }
    /// Refuses a request from what it alone says, before any database turn: a credential not
    /// shaped like one, or an address whose credentials keep being refused. Most callers
    /// refuse nothing here.
    fn gate(self, _state: &State, _input: &Input) -> Result<()> {
        Ok(())
    }
    /// Told that `authorize` refused the request with `error`, for a caller that counts such
    /// refusals.
    fn refused(self, _state: &State, _input: &Input, _error: &Error) {}
    /// The one DSP whose data the caller acts on, for a write's cache: its write evicts only
    /// that DSP's cached reads and those every DSP shares. With none, the write may change
    /// anything, so it advances the global revision.
    fn tenant(self, _who: &Self::Who) -> Option<&str> {
        None
    }
}
#[derive(Clone, Copy)]
pub struct Public;
#[derive(Clone, Copy)]
pub struct Session;
/// A platform owner. The few writes that ask them to have verified who they are recently,
/// such as removing a DSP, ask for it themselves.
#[derive(Clone, Copy)]
pub struct PlatformOwner;
#[derive(Clone, Copy)]
pub struct Dsp(pub &'static str);

impl Grant for Public {
    type Who = ();
    fn access(self) -> Access {
        Access::Public
    }
    fn authorize(self, db: &Store, input: &Input) -> Result<()> {
        if let Some(owner) = input.owner {
            ensure(
                db.dsp_owning(owner)?.is_some_and(|dsp| db.serves(&dsp)),
                "not_found",
                404,
            )?;
        }
        Ok(())
    }
}
impl Grant for Session {
    type Who = Auth;
    fn access(self) -> Access {
        Access::Session
    }
    fn authorize(self, db: &Store, input: &Input) -> Result<Auth> {
        Public.authorize(db, input)?;
        let support = input.support_read_token(db.config.development);
        let raw = if let Some(raw) = input.observation_token(&db.config)? {
            crate::accounts::browser::at_origin(&db.config, input)?;
            raw
        } else if let Some(raw) = input.agent_token(&db.config)? {
            crate::accounts::browser::at_origin(&db.config, input)?;
            raw
        } else if support.is_empty() {
            let session = input.session_token(db.config.development);
            ensure(
                !session.starts_with(crate::accounts::browser::PREFIX)
                    && !session.starts_with(crate::accounts::browser::WRITE_PREFIX),
                "sign_in_required",
                401,
            )?;
            session
        } else {
            ensure(
                support.starts_with(crate::support::browser::PREFIX),
                "sign_in_required",
                401,
            )?;
            support
        };
        let auth = db.authenticate(raw, &input.site)?;
        // An agent's session changes nothing of the account's own security, as signing its
        // people out: those are a person's, verified recently.
        ensure(
            !crate::accounts::browser::agent(&auth)
                || input.method == Method::GET
                || !input.path.starts_with("/api/auth/security/"),
            "agent_session_not_recent",
            403,
        )?;
        if crate::accounts::browser::read_only(&auth) {
            ensure(
                input.method == Method::GET
                    || (input.method == Method::POST && input.path == "/api/session/dsp"),
                if auth.raw.starts_with(crate::accounts::browser::PREFIX) {
                    "observation_read_only"
                } else {
                    "support_read_only"
                },
                403,
            )?;
        }
        {
            let mut trace = input
                .trace
                .lock()
                .unwrap_or_else(|poison| poison.into_inner());
            trace.actor = Some(auth.user.id.clone());
            trace.agent_session |= crate::accounts::browser::agent(&auth);
            trace.account = Some(crypto::sign(
                &db.key,
                &format!("account:{}", auth.user.email.to_lowercase()),
            ));
        }
        if input.method == Method::POST {
            let sent = input.header("x-csrf-token");
            ensure(crypto::equal(&auth.csrf, sent), "csrf_required", 403)?;
        }
        if input.path != "/api/session"
            && input.path != "/api/auth/logout"
            && !input.path.starts_with("/api/auth/security/")
        {
            db.ensure_mfa(&auth)?;
        }
        Ok(auth)
    }
}
impl Grant for PlatformOwner {
    type Who = Auth;
    fn access(self) -> Access {
        Access::PlatformOwner
    }
    fn authorize(self, db: &Store, input: &Input) -> Result<Auth> {
        let auth = Session.authorize(db, input)?;
        ensure(auth.user.platform_owner, "platform_owner_required", 403)?;
        Ok(auth)
    }
}
impl Grant for Dsp {
    type Who = Context;
    fn access(self) -> Access {
        Access::Dsp(self.0)
    }
    fn authorize(self, db: &Store, input: &Input) -> Result<Context> {
        let auth = Session.authorize(db, input)?;
        let context = db.from_view(&auth, input.header("x-dispatch-view"), self.0)?;
        ensure(
            input
                .owner
                .is_none_or(|owner| context.dsp.custom_id.as_deref() == Some(owner)),
            "not_found",
            404,
        )?;
        input
            .trace
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .tenant = Some(context.dsp.id.clone());
        Ok(context)
    }
    fn tenant(self, who: &Context) -> Option<&str> {
        Some(&who.dsp.id)
    }
}
impl Dsp {
    /// Checks again, after work done outside the database, that the member may still do this.
    pub fn revalidate(self, db: &Store, context: &Context) -> Result<Context> {
        db.revalidate(context, self.0)
    }
}

/// What a database handler works with: who is calling, and the shared state.
pub struct Ctx<'a, W> {
    pub state: &'a State,
    who: W,
}
impl<W> std::ops::Deref for Ctx<'_, W> {
    type Target = W;
    fn deref(&self) -> &W {
        &self.who
    }
}
impl Ctx<'_, Auth> {
    /// The signed-in user's id, for the audit log.
    pub fn actor(&self) -> &str {
        self.who.user.id.as_str()
    }
}
impl Ctx<'_, Context> {
    pub fn actor(&self) -> &str {
        self.who.actor()
    }
    pub fn dsp_id(&self) -> &str {
        self.who.dsp.id.as_str()
    }
}
pub type Anyone<'a> = Ctx<'a, ()>;
pub type User<'a> = Ctx<'a, Auth>;
pub type Member<'a> = Ctx<'a, Context>;

/// Which database access a route's work runs under.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Work {
    /// One closure under the shared lock: `State::read`.
    Read,
    /// One closure under the exclusive platform lock, which says what it changes once its
    /// caller is authorized: `State::changed`.
    Write,
    /// As `Write`, changing only this kind of its DSP's data, as its owner reviewed: it evicts
    /// only the cached reads that depend on it.
    Scoped(DataDomain),
    /// Reviewed leases, checkpoints and sessions, under the exclusive lock without evicting data.
    Bookkeeping,
    /// An async handler that makes its own `State::read` and `State::write` calls.
    Async,
    /// An async handler, as `Async`, given a file as it arrives rather than a JSON body.
    Upload,
    /// Answered from memory, before the query and body are even parsed.
    Memory,
}

/// A route's handler, told its work, a write saying what it changes once it knows its caller,
/// with `State::changed`.
type Blocking = Arc<dyn Fn(&Store, &State, &Input, Work) -> Result<Reply> + Send + Sync>;
/// A route's gate: its access's `Grant::gate`, run before the database is asked for.
type Gate = Arc<dyn Fn(&State, &Input) -> Result<()> + Send + Sync>;
type Pending = Pin<Box<dyn Future<Output = Result<Reply>> + Send>>;
pub type Served = Pin<Box<dyn Future<Output = Response> + Send>>;
type Uploaded = Arc<dyn Fn(Arc<State>, Input, Upload) -> Pending + Send + Sync>;
/// Signs in the caller of a protocol route under the shared lock, counts the call, and puts
/// who it is in the request's extensions.
type Signer = Arc<
    dyn Fn(&Store, &State, &Input) -> Result<Box<dyn FnOnce(&mut Extensions) + Send>> + Send + Sync,
>;
enum Handler {
    Blocking(Blocking),
    Async(Arc<dyn Fn(Arc<State>, Input) -> Pending + Send + Sync>),
    /// Its most bytes, and the handler.
    Upload(u64, Uploaded),
    Memory(fn(&State) -> Reply),
    Protocol(Signer, fn(Request) -> Served),
    Open(fn(Arc<State>, Request) -> Served),
    Page(fn(Arc<State>, Request) -> Served),
}

/// The paths a logged route covers, and the route the request log names them by.
pub(super) struct LogLabel {
    prefix: &'static str,
    /// Every path that begins with `prefix`, rather than only `prefix` itself.
    beneath: bool,
    label: String,
}
impl LogLabel {
    pub(super) fn names(&self, path: &str) -> Option<&str> {
        let covered = if self.beneath {
            path.starts_with(self.prefix)
        } else {
            path == self.prefix
        };
        covered.then_some(self.label.as_str())
    }
}
pub struct Route {
    pub(super) owner: Option<&'static str>,
    pub method: Method,
    pub path: &'static str,
    pub access: Access,
    pub work: Work,
    pub invalidates_schedules: bool,
    logged: bool,
    gate: Gate,
    handler: Handler,
}

fn blocking<A: Grant>(
    path: &'static str,
    access: A,
    work: Work,
    method: Method,
    handler: impl Fn(&Store, &Ctx<'_, A::Who>, &Input) -> Result<Reply> + Send + Sync + 'static,
) -> Route {
    let handler = move |db: &Store, state: &State, input: &Input, work: Work| {
        let who = access
            .authorize(db, input)
            .inspect_err(|error| access.refused(state, input, error))?;
        access.admit(state, &who)?;
        // A write on a DSP's route changes that DSP's data, or the kind of it it names, and any
        // other changes anything.
        match work {
            Work::Write => state.changed(access.tenant(&who)),
            Work::Scoped(domain) => state.changed_in(access.tenant(&who), domain),
            _ => {}
        }
        handler(db, &Ctx { state, who }, input)
    };
    let handler = Handler::Blocking(Arc::new(handler));
    Route::new(method, path, access, work, handler)
}
/// `GET path`: authorizes, then runs the handler, in one shared-lock database closure.
pub fn read<A: Grant>(
    path: &'static str,
    access: A,
    handler: impl Fn(&Store, &Ctx<'_, A::Who>, &Input) -> Result<Reply> + Send + Sync + 'static,
) -> Route {
    blocking(path, access, Work::Read, Method::GET, handler)
}
/// An expensive cached DSP read. Waiters hold no database slot; each checks its
/// credentials before waiting and again alongside the handler's read afterward.
pub fn coalesced_read(
    path: &'static str,
    access: Dsp,
    handler: impl Fn(&Store, &Member<'_>, &Input) -> Result<Reply> + Send + Sync + 'static,
) -> Route {
    coalesced_read_by(
        path,
        access,
        |_, _, input| Ok(serde_json::to_string(&(&input.path, &input.query))?),
        handler,
    )
}
/// Like `coalesced_read`, keyed by the underlying cached read rather than its page or
/// date alias. The key reads only cheap metadata after authorization. Every waiter
/// still authorizes and runs its own handler with the latest data.
pub fn coalesced_read_by(
    path: &'static str,
    access: Dsp,
    key: impl Fn(&Store, &Member<'_>, &Input) -> Result<String> + Send + Sync + 'static,
    handler: impl Fn(&Store, &Member<'_>, &Input) -> Result<Reply> + Send + Sync + 'static,
) -> Route {
    let key = Arc::new(key);
    let mut route = read(path, access, handler);
    let Handler::Blocking(handler) = route.handler else {
        unreachable!()
    };
    route.handler = Handler::Async(Arc::new(move |state, input| {
        let handler = handler.clone();
        let key = key.clone();
        Box::pin(async move {
            let checking = input.clone();
            let shared = state.clone();
            let key = state
                .read(move |db| {
                    let who = access.authorize(db, &checking)?;
                    let context = Ctx {
                        state: &shared,
                        who,
                    };
                    Ok(serde_json::to_string(&(
                        context.dsp_id(),
                        path,
                        key(db, &context, &checking)?,
                    ))?)
                })
                .await?;
            let turn = state.read_turns.enter(key).await?;
            let shared = state.clone();
            state
                .read(move |db| {
                    let _turn = turn;
                    handler(db, &shared, &input, Work::Read)
                })
                .await
        })
    }));
    route
}
/// `POST path`: authorizes, then runs the handler, in one closure under the platform write lock.
pub fn write<A: Grant>(
    path: &'static str,
    access: A,
    handler: impl Fn(&Store, &Ctx<'_, A::Who>, &Input) -> Result<Reply> + Send + Sync + 'static,
) -> Route {
    blocking(path, access, Work::Write, Method::POST, handler)
}
fn asynchronous<A: Grant, F>(
    method: Method,
    path: &'static str,
    access: A,
    handler: impl Fn(Arc<State>, Input, A) -> F + Send + Sync + 'static,
) -> Route
where
    F: Future<Output = Result<Reply>> + Send + 'static,
{
    let handler = move |state, input| Box::pin(handler(state, input, access)) as Pending;
    let handler = Handler::Async(Arc::new(handler));
    Route::new(method, path, access, Work::Async, handler)
}
/// `GET path` for work that waits outside the database. The handler receives the
/// registered access and must call `access.authorize(db, &input)` inside its own
/// `state.read`/`state.write` closure; leaving `access` unused fails the build's lints.
pub fn async_get<A: Grant, F>(
    path: &'static str,
    access: A,
    handler: impl Fn(Arc<State>, Input, A) -> F + Send + Sync + 'static,
) -> Route
where
    F: Future<Output = Result<Reply>> + Send + 'static,
{
    asynchronous(Method::GET, path, access, handler)
}
/// `POST path` for work that waits outside the database. See [`async_get`].
pub fn async_post<A: Grant, F>(
    path: &'static str,
    access: A,
    handler: impl Fn(Arc<State>, Input, A) -> F + Send + Sync + 'static,
) -> Route
where
    F: Future<Output = Result<Reply>> + Send + 'static,
{
    asynchronous(Method::POST, path, access, handler)
}
/// `POST path` taking a file as it arrives, of at most `limit` bytes, which may not exceed
/// [`UPLOAD_LIMIT`]: `application/octet-stream` of a stated length, its name and the like in
/// the query. As with [`async_get`], the handler calls `access.authorize(db, &input)` itself,
/// before it reads the upload.
pub fn upload<A: Grant, F>(
    path: &'static str,
    access: A,
    limit: u64,
    handler: impl Fn(Arc<State>, Input, A, Upload) -> F + Send + Sync + 'static,
) -> Route
where
    F: Future<Output = Result<Reply>> + Send + 'static,
{
    assert!(limit <= UPLOAD_LIMIT, "{path}: an upload of at most 100 MB");
    let handler =
        move |state, input, upload| Box::pin(handler(state, input, access, upload)) as Pending;
    let handler = Handler::Upload(limit, Arc::new(handler));
    Route::new(Method::POST, path, access, Work::Upload, handler)
}
/// `method path` for a protocol an agent speaks whose requests the handler reads itself,
/// such as MCP. The caller is signed in and counted first, under the shared lock; the
/// handler then finds who it is (`A::Who`) and the server's `Arc<State>` in the request's
/// extensions.
pub fn agent_protocol<A: Grant>(
    method: Method,
    path: &'static str,
    access: A,
    handler: fn(Request) -> Served,
) -> Route
where
    A::Who: Clone + Sync,
{
    let signer: Signer = Arc::new(move |db: &Store, state: &State, input: &Input| {
        let who = access
            .authorize(db, input)
            .inspect_err(|error| access.refused(state, input, error))?;
        access.admit(state, &who)?;
        Ok(Box::new(move |extensions: &mut Extensions| {
            extensions.insert(who);
        }))
    });
    let handler = Handler::Protocol(signer, handler);
    Route::new(method, path, access, Work::Async, handler)
}
/// How an agent's request ended, as its route saw it, for the agents' piece to record.
pub struct Answered<'a> {
    /// The route's registered path.
    pub path: &'static str,
    pub at: i64,
    pub ms: u128,
    pub bytes: u64,
    pub status: u16,
    /// The code the route failed with, when it failed rather than answered.
    pub failed: Option<&'a str>,
}
/// A public `method path` whose requests the handler reads and answers itself, as OAuth's
/// form posts and redirects need. Such a path sits outside `/api/`, so the JSON-only rule
/// and the Origin check that guard the dashboard's API never apply to it.
/// Shared callbacks use the admin hostname; custom callbacks use their owner's hostname.
pub fn protocol(
    method: Method,
    path: &'static str,
    handler: fn(Arc<State>, Request) -> Served,
) -> Route {
    Route::new(method, path, Public, Work::Async, Handler::Open(handler))
}
/// A public `GET` page of Dispatch's own that the handler answers itself, at every address:
/// one that sets its own rules, as for an outside service's scripts.
pub fn page(path: &'static str, handler: fn(Arc<State>, Request) -> Served) -> Route {
    Route {
        handler: Handler::Page(handler),
        ..protocol(Method::GET, path, handler)
    }
}
/// A member's access, for a frame's page. A page's own requests name the member's view in a
/// header, which a frame's request can't carry, so its address names it.
#[derive(Clone, Copy)]
struct InFrame(Dsp);
impl Grant for InFrame {
    type Who = Context;
    fn access(self) -> Access {
        self.0.access()
    }
    fn authorize(self, db: &Store, input: &Input) -> Result<Context> {
        let mut input = input.clone();
        let view = input.query.get("view").and_then(|view| view.as_str());
        if let Some(view) = view.and_then(|view| view.parse().ok()) {
            input.headers.insert("x-dispatch-view", view);
        }
        self.0.authorize(db, &input)
    }
}
/// `GET path` for the feature's `frames`, each a page one of its dashboard pages shows in a
/// frame at the same address, under rules of its own: `path` ends in `{frame}`, the part of
/// the frame's entry after its feature, with `-` for `_`. Its address names the member's
/// view as `view`, and `theme=dark` for the dashboard's dark theme.
pub fn frames(path: &'static str, access: Dsp, frames: &'static [Frame]) -> Route {
    assert!(path.ends_with("/{frame}"), "{path}: ends in {{frame}}");
    for frame in frames {
        frame.check(path);
    }
    read(path, InFrame(access), move |_, c, input| {
        let frame = frames
            .iter()
            .find(|frame| frame.address() == input.param("frame"))
            .ok_or_else(|| Error::new("not_found", 404))?;
        let dark = input.query.get("theme").and_then(|theme| theme.as_str()) == Some("dark");
        Ok(Reply::frame(frame.page(dark, c.state.config.development)))
    })
}
/// A public `GET` answered from memory: no session, query, body or database.
pub fn probe(path: &'static str, handler: fn(&State) -> Reply) -> Route {
    let handler = Handler::Memory(handler);
    Route::new(Method::GET, path, Public, Work::Memory, handler)
}

impl Route {
    fn new<A: Grant>(
        method: Method,
        path: &'static str,
        access: A,
        work: Work,
        handler: Handler,
    ) -> Self {
        Route {
            owner: None,
            method,
            path,
            access: access.access(),
            work,
            invalidates_schedules: false,
            logged: false,
            gate: Arc::new(move |state, input| access.gate(state, input)),
            handler,
        }
    }
    /// The owner's reviewed write changes only bookkeeping, never data a cached read
    /// uses. It keeps the write lock and all of the route's authorization checks.
    pub fn bookkeeping(mut self) -> Self {
        assert_eq!(self.work, Work::Write);
        self.work = Work::Bookkeeping;
        self
    }
    /// The owner's reviewed write changes only `domain` of its DSP's data: it evicts only the
    /// cached reads that depend on it, keeping the write lock and all of the route's checks.
    pub fn changes(mut self, domain: DataDomain) -> Self {
        assert_eq!(self.work, Work::Write);
        self.work = Work::Scoped(domain);
        self
    }
    /// Wakes the scheduler after the handler succeeds, because the route
    /// changes which DSPs or schedules exist.
    pub fn invalidates_schedules(mut self) -> Self {
        self.invalidates_schedules = true;
        self
    }
    /// Names its requests in the request log by its pattern even when one is refused before
    /// the route reads it, each `{name}` spelled `:name`. A pattern's parameter must end it,
    /// and names every path beneath the part before it.
    pub fn logged(mut self) -> Self {
        self.logged = true;
        self
    }
    /// How the request log names the paths it covers, when it is logged.
    pub(super) fn log_label(&self) -> Option<LogLabel> {
        if !self.logged {
            return None;
        }
        let Some(start) = self.path.find('{') else {
            return Some(LogLabel {
                prefix: self.path,
                beneath: false,
                label: self.path.to_owned(),
            });
        };
        let name = self.path[start..]
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
            .filter(|name| !name.contains(['/', '{', '}']))
            .unwrap_or_else(|| panic!("{}: a logged pattern's parameter ends it", self.path));
        let prefix = &self.path[..start];
        Some(LogLabel {
            prefix,
            beneath: true,
            label: format!("{prefix}:{name}"),
        })
    }
    /// Answers `GET` although it was registered with `write`, for a read that
    /// still has to record something.
    pub fn get(mut self) -> Self {
        self.method = Method::GET;
        self
    }
    /// Answers `POST` although it was registered with `read`, for a question asked in a
    /// body, which changes nothing.
    pub fn post(mut self) -> Self {
        assert_eq!(self.work, Work::Read);
        self.method = Method::POST;
        self
    }
    pub(super) async fn serve(&self, state: Arc<State>, request: Request) -> Response {
        // An agent's call is noted as the request goes, and handed to the agents' piece once
        // answered, which records it in memory, so recording it never waits for the database.
        let call = matches!(self.access, Access::Agent(_)).then(|| {
            let trace = request.extensions().get::<RequestTrace>().cloned();
            (crate::db::now(), std::time::Instant::now(), trace)
        });
        let answer = self.answer(state.clone(), request);
        let answer = match self.owner {
            Some(owner) => {
                crate::server::state::FEATURE_OWNER
                    .scope(owner, answer)
                    .await
            }
            None => answer.await,
        };
        let (response, failed) = match answer {
            Ok(response) => (response, None),
            Err(error) => {
                let code = error.code.clone();
                (middleware::failure(error), Some(code))
            }
        };
        if let (Some((at, started, Some(trace))), Some(agents)) = (call, registry().agents) {
            let noted = trace
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .agent
                .take();
            let size = response.body().size_hint();
            (agents.answered)(
                &state,
                noted,
                Answered {
                    path: self.path,
                    at,
                    ms: started.elapsed().as_millis(),
                    bytes: size.exact().unwrap_or(size.lower()),
                    status: response.status().as_u16(),
                    failed: failed.as_deref(),
                },
            );
        }
        response
    }
    async fn answer(&self, state: Arc<State>, request: Request) -> Result<Response> {
        let request = match self.owner {
            Some(owner) => self.admit_owner(owner, &state, request).await?,
            None => request,
        };
        self.refuse_read_only(&state, &request)?;
        self.dispatch(state, request).await
    }
    /// The request to a custom feature's route, marked with the `owner` it belongs to, once
    /// its address, and on a DSP's route its caller's view, are that owner's DSP.
    async fn admit_owner(
        &self,
        owner: &'static str,
        state: &Arc<State>,
        request: Request,
    ) -> Result<Request> {
        let (mut parts, body) = request.into_parts();
        parts.extensions.insert(input::FeatureOwner(owner));
        let input = middleware::head(state, &parts, self.path)?;
        let dsp_route = matches!(self.access, Access::Dsp(_));
        let admin = matches!(input.site, Site::Admin);
        ensure(
            matches!(&input.site, Site::Dsp(_)) || (admin && dsp_route),
            "not_found",
            404,
        )?;
        state
            .read(move |db| {
                // Only at the address of the DSP whose custom ID owns it, or the admin's.
                let own = db
                    .dsp_owning(owner)?
                    .filter(|dsp| db.serves(dsp))
                    .ok_or_else(|| Error::new("not_found", 404))?;
                ensure(
                    admin
                        || matches!(&input.site, Site::Dsp(code)
                            if own.code.as_deref() == Some(code.as_str())),
                    "not_found",
                    404,
                )?;
                if dsp_route {
                    let auth = Session.authorize(db, &input)?;
                    ensure(!admin || auth.user.platform_owner, "not_found", 404)?;
                    let context = db.from_view(
                        &auth,
                        input.header("x-dispatch-view"),
                        crate::tenancy::roles::ACCESS,
                    )?;
                    ensure(context.dsp.id == own.id, "not_found", 404)?;
                }
                Ok(())
            })
            .await?;
        Ok(Request::from_parts(parts, body))
    }
    /// Refuses all but reads from a browser sending a support or observation credential, valid
    /// or not: even public routes and GET routes registered as writes cannot mutate with one.
    /// The POSTs it may make open a signed view, which skips its visit audit, and exchange an
    /// observation token. `Session` holds the session itself to reading, once it is known.
    fn refuse_read_only(&self, state: &State, request: &Request) -> Result<()> {
        let support = input::cookies(
            request.headers(),
            "dispatch_support_read",
            state.config.development,
        )
        .next()
        .is_some();
        let observation = crate::accounts::browser::restricted_request(request.headers());
        if support || observation {
            let view = self.path == "/api/session/dsp" && request.method() == Method::POST;
            let exchange = observation
                && !support
                && self.path == crate::accounts::browser::EXCHANGE
                && request.method() == Method::POST;
            ensure(
                view || exchange
                    || (request.method() == Method::GET
                        && matches!(self.work, Work::Read | Work::Memory)),
                if observation {
                    "observation_read_only"
                } else {
                    "support_read_only"
                },
                403,
            )?;
        }
        Ok(())
    }
    /// Reads the request as the route's kind of handler takes it, and answers with what that
    /// handler makes of it.
    async fn dispatch(&self, state: Arc<State>, request: Request) -> Result<Response> {
        let handler = match &self.handler {
            Handler::Memory(handler) => return Ok(handler(&state).into_response()),
            Handler::Async(handler) => {
                let input = middleware::input(&state, request, self.path).await?;
                (self.gate)(&state, &input)?;
                return Ok(handler(state, input).await?.into_response());
            }
            Handler::Protocol(signer, handler) => {
                let request = self.signed(signer.clone(), state, request).await?;
                return Ok(handler(request).await);
            }
            // Shared sign-in and provider callbacks use the admin. A custom callback has
            // already been admitted at its owner's hostname above.
            Handler::Open(handler) => {
                let admin = request.extensions().get::<Site>() == Some(&Site::Admin);
                ensure(self.owner.is_some() || admin, "not_found", 404)?;
                return Ok(handler(state, request).await);
            }
            Handler::Page(handler) => return Ok(handler(state, request).await),
            Handler::Upload(limit, handler) => {
                let (parts, body) = request.into_parts();
                let input = middleware::head(&state, &parts, self.path)?;
                (self.gate)(&state, &input)?;
                let upload = Upload::begin(&parts, body, *limit)?;
                return Ok(handler(state, input, upload).await?.into_response());
            }
            Handler::Blocking(handler) => handler.clone(),
        };
        let input = middleware::input(&state, request, self.path).await?;
        (self.gate)(&state, &input)?;
        let shared = state.clone();
        let changes = self.work;
        let work = move |db: &Store| handler(db, &shared, &input, changes);
        let reply = match self.work {
            Work::Read => state.read(work).await?,
            // A write evicts what its handler says it changed, once its caller is authorized.
            _ => state.write(Changes::Nothing, work).await?,
        };
        if self.invalidates_schedules {
            state
                .schedule_revision
                .fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        Ok(reply.into_response())
    }
    /// The request with its agent signed in and counted, carrying who it is and the server's
    /// state for the protocol's handler. The body keeps the usual limits.
    async fn signed(&self, signer: Signer, state: Arc<State>, request: Request) -> Result<Request> {
        let (mut parts, body) = request.into_parts();
        let input = middleware::head(&state, &parts, self.path)?;
        (self.gate)(&state, &input)?;
        middleware::json_only(&parts)?;
        let body = middleware::bytes(body).await?;
        // What the message calls, if anything, before the caller is even counted: a call
        // refused for its rate is still noted as what it called.
        if let Some(agents) = registry().agents {
            (agents.called)(&input.trace, &body);
        }
        let shared = state.clone();
        let who = state.read(move |db| signer(db, &shared, &input)).await?;
        who(&mut parts.extensions);
        parts.extensions.insert(state);
        Ok(Request::from_parts(parts, Body::from(body)))
    }
}
