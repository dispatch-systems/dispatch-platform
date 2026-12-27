//! A provider over plain HTTP from this process, with the session a browser signed
//! in. Signing in stays in the browser; only a collection's repeated reads come here.
//! Requests keep to the browser's egress rules: the provider's own HTTPS hosts on
//! public IPv4 addresses, no redirects or ambient proxies, bounded in size and time.
//! Session cookies stay in memory, for the job or a reader that goes on after it, and are
//! never logged; the only copy written is the one a sign-in leaves for the next job, encrypted
//! (`saved`).
use super::{browseros, egress};
use crate::{Error, Result, db::s};
use reqwest::{
    Client, Response, StatusCode,
    cookie::{CookieStore, Jar},
    dns::{Addrs, Name, Resolve, Resolving},
    header::{CONTENT_ENCODING, CONTENT_TYPE, HeaderValue},
    redirect::Policy,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    io::Read,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use url::Url;

/// As much as a reader in the tab accepts.
const LIMIT: usize = 2 * 1024 * 1024;
/// The local stand-in's host.
pub const FIXTURE: &str = "fixture.dispatch.invalid";

/// The hosts a provider's own requests go to, declared by its collector. They are
/// reached only over HTTPS on port 443, at public IPv4 addresses.
pub struct RequestHosts {
    pub allowed: fn(&str) -> bool,
    /// The domains whose browser cookies its requests carry.
    pub cookies: fn(&str) -> bool,
    /// Over HTTP/2 with compression; otherwise uncompressed HTTP/1.1.
    pub http2: bool,
}
impl RequestHosts {
    pub fn allows(&self, url: &Url) -> bool {
        url.username().is_empty()
            && url.password().is_none()
            && url.fragment().is_none()
            && url.scheme() == "https"
            && url.port_or_known_default() == Some(443)
            && (self.allowed)(url.host_str().unwrap_or(""))
    }
}

/// Where requests may go: one provider's hosts, or the local stand-in the browser
/// was pointed at.
#[derive(Clone, Copy)]
enum Hosts {
    Provider(&'static RequestHosts),
    Fixture(u16),
}
impl Hosts {
    /// Where a session at `origin` may go: the local stand-in it names, or `hosts` when the
    /// origin is one of theirs.
    fn of(origin: &str, hosts: &'static RequestHosts) -> Result<Self> {
        let url = Url::parse(origin).map_err(|_| Error::new("egress_denied", 403))?;
        match url.host_str() {
            Some(FIXTURE) => Ok(Self::Fixture(
                url.port().ok_or_else(|| Error::new("egress_denied", 403))?,
            )),
            Some(host) if (hosts.allowed)(host) => Ok(Self::Provider(hosts)),
            _ => Err(Error::new("egress_denied", 403)),
        }
    }
    fn allows(self, url: &Url) -> bool {
        match self {
            Self::Provider(hosts) => hosts.allows(url),
            Self::Fixture(port) => {
                url.username().is_empty()
                    && url.password().is_none()
                    && url.fragment().is_none()
                    && url.scheme() == "http"
                    && url.host_str() == Some(FIXTURE)
                    && url.port() == Some(port)
            }
        }
    }
    fn cookie(self, domain: &str) -> bool {
        match self {
            Self::Provider(hosts) => (hosts.cookies)(domain),
            Self::Fixture(_) => domain == FIXTURE,
        }
    }
    fn http2(self) -> bool {
        matches!(self, Self::Provider(hosts) if hosts.http2)
    }
}
/// Resolves only allowed hosts, and only to public IPv4 addresses.
struct Resolver(Hosts);
impl Resolve for Resolver {
    fn resolve(&self, name: Name) -> Resolving {
        let hosts = self.0;
        Box::pin(async move {
            let host = name.as_str().to_owned();
            let addresses: Vec<SocketAddr> = match hosts {
                Hosts::Fixture(port) if host == FIXTURE => {
                    vec![SocketAddr::from(([127, 0, 0, 1], port))]
                }
                Hosts::Provider(provider) if (provider.allowed)(&host) => {
                    tokio::net::lookup_host((host, 443))
                        .await?
                        .filter(|a| a.is_ipv4() && egress::public_address(a.ip()))
                        .collect()
                }
                _ => Vec::new(),
            };
            if addresses.is_empty() {
                return Err("egress_denied".into());
            }
            Ok(Box::new(addresses.into_iter()) as Addrs)
        })
    }
}

/// Why a response was not used.
pub enum Refusal {
    /// Throttled, failing or unreachable: the same as a tab that could not load it.
    Unavailable,
    /// Anything else, named by a fixed label.
    Unreadable(&'static str),
}

/// A wire read's refusal, with the response's status and requested retry delay when it
/// reached the provider. No response body, address or session is retained in the error.
pub struct WireError {
    pub refusal: Refusal,
    pub status: Option<u16>,
    pub retry_after: Option<Duration>,
}
impl From<Refusal> for WireError {
    fn from(refusal: Refusal) -> Self {
        Self {
            refusal,
            status: None,
            retry_after: None,
        }
    }
}
impl WireError {
    /// `refusal` of a response with `status`.
    fn of(status: StatusCode, refusal: Refusal) -> Self {
        Self {
            refusal,
            status: Some(status.as_u16()),
            retry_after: None,
        }
    }
    /// A response's refusal when the provider throttled it, with the delay it asked for, or
    /// is failing.
    fn unavailable(response: &Response) -> Option<Self> {
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Some(Self {
                retry_after: retry_after(response.headers().get(reqwest::header::RETRY_AFTER)),
                ..Self::of(status, Refusal::Unavailable)
            });
        }
        status
            .is_server_error()
            .then(|| Self::of(status, Refusal::Unavailable))
    }
}
/// The refusal of a response its reader has no use for, by `label`. A 428 keeps its own name:
/// the provider asks for something first, which its collector may know.
fn unexpected(status: StatusCode, label: &'static str) -> Refusal {
    Refusal::Unreadable(match status {
        StatusCode::PRECONDITION_REQUIRED => "http_precondition_required",
        _ => label,
    })
}

/// An HTTP date, as `Tue, 17 Nov 2026 08:12:31 GMT`, in milliseconds since the epoch.
fn http_date(value: &str) -> Option<i64> {
    let at = jiff::fmt::rfc2822::DateTimeParser::new().parse_timestamp(value);
    at.ok().map(jiff::Timestamp::as_millisecond)
}

/// Retry-After's seconds or HTTP date. A date already passed permits an immediate retry.
fn retry_after(value: Option<&reqwest::header::HeaderValue>) -> Option<Duration> {
    let value = value?.to_str().ok()?.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse::<u64>().ok().map(Duration::from_secs);
    }
    let at = http_date(value)?;
    Some(Duration::from_millis(
        at.saturating_sub(crate::db::now()).max(0) as u64,
    ))
}

/// A provider's session as a signed-in browser held it: the cookies its requests carry and
/// the browser's user agent, so a reader can go on with it after the browser closes. Kept in
/// memory, but for the copy a sign-in saves for the next job, encrypted (`saved`).
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignedIn {
    /// The provider's origin: one of its hosts, or the local stand-in.
    pub origin: String,
    pub cookies: Vec<Cookie>,
    pub user_agent: String,
}
/// One cookie of a session, as the browser held it.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cookie {
    pub name: String,
    pub value: String,
    pub domain: String,
    pub path: String,
    pub secure: bool,
    /// When the browser stops sending it, in milliseconds since the epoch: none for a session
    /// cookie. Required in a saved session, so one saved before cookies kept their expiry no
    /// longer opens.
    #[serde(deserialize_with = "Option::deserialize")]
    pub expires: Option<i64>,
}
impl Cookie {
    /// Whether it is the same cookie as `other`: the same name on the same domain and path.
    fn same(&self, other: &Cookie) -> bool {
        (&self.name, &self.domain, &self.path) == (&other.name, &other.domain, &other.path)
    }
    /// Whether it has expired by `now`, in milliseconds since the epoch: a browser would no
    /// longer send it.
    fn expired(&self, now: i64) -> bool {
        self.expires.is_some_and(|at| at <= now)
    }
}
impl SignedIn {
    /// It without the cookies expired by now, which a browser would no longer send.
    pub fn unexpired(mut self) -> Self {
        let now = crate::db::now();
        self.cookies.retain(|cookie| !cookie.expired(now));
        self
    }
    /// What `browser` holds for the provider at `origin`, one of its `hosts`: its cookies
    /// on the hosts' cookie domains, and its user agent.
    pub async fn of(
        browser: &browseros::Session,
        origin: &str,
        hosts: &'static RequestHosts,
    ) -> Result<Self> {
        let carried = Hosts::of(origin, hosts)?;
        let cookies = browser
            .command("Storage.getCookies", json!({}), None)
            .await?;
        let version = browser
            .command("Browser.getVersion", json!({}), None)
            .await?;
        let cookies = cookies["cookies"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|cookie| carried.cookie(s(cookie, "domain").trim_start_matches('.')))
            .map(|cookie| Cookie {
                name: s(cookie, "name").into(),
                value: s(cookie, "value").into(),
                domain: s(cookie, "domain").into(),
                path: s(cookie, "path").into(),
                secure: cookie["secure"] == true,
                // In seconds since the epoch, but for a session cookie.
                expires: cookie["expires"]
                    .as_f64()
                    .filter(|_| cookie["session"] != true)
                    .map(|seconds| (seconds * 1000.0) as i64),
            })
            .collect();
        Ok(Self {
            origin: origin.trim_end_matches('/').to_owned(),
            cookies,
            user_agent: s(&version, "userAgent").into(),
        })
    }
}

/// The cookies a client carries, and the last each reply set of each cookie since: what
/// `Http::session` answers the session as the replies left it.
struct Carried {
    jar: Jar,
    set: Mutex<Vec<Replied>>,
}
/// A cookie a reply set: one to keep, or one it removed, sent already expired.
struct Replied {
    cookie: Cookie,
    removed: bool,
}
impl CookieStore for Carried {
    fn set_cookies(&self, headers: &mut dyn Iterator<Item = &HeaderValue>, url: &Url) {
        let headers: Vec<&HeaderValue> = headers.collect();
        if let Ok(mut set) = self.set.lock() {
            for replied in headers.iter().filter_map(|header| replied(header, url)) {
                // A cookie set again replaces what was set of it before, so a client kept
                // long holds no more than the cookies it was sent.
                set.retain(|kept| !kept.cookie.same(&replied.cookie));
                set.push(replied);
            }
        }
        self.jar.set_cookies(&mut headers.into_iter(), url);
    }
    fn cookies(&self, url: &Url) -> Option<HeaderValue> {
        self.jar.cookies(url)
    }
}
/// The cookie a `Set-Cookie` header from `url` sets, as a browser would hold it: on the
/// domain it names, with a leading dot, or on the host alone, on the path it names or the
/// address's own directory, and until its Max-Age, or else its Expires, runs out. None for one
/// it may not set, on a domain the host isn't in.
fn replied(header: &HeaderValue, url: &Url) -> Option<Replied> {
    let parsed = cookie::Cookie::parse(header.to_str().ok()?).ok()?;
    let host = url.host_str()?;
    let domain = match parsed.domain().map(|domain| domain.trim_start_matches('.')) {
        Some(domain) if host == domain || host.ends_with(&format!(".{domain}")) => {
            format!(".{domain}")
        }
        Some(_) => return None,
        None => host.to_owned(),
    };
    let path = match parsed.path() {
        Some(path) if path.starts_with('/') => path.to_owned(),
        _ => match url.path().rfind('/') {
            Some(0) | None => "/".to_owned(),
            Some(end) => url.path()[..end].to_owned(),
        },
    };
    let now = crate::db::now();
    let expires = match parsed.max_age() {
        Some(age) => {
            Some(now.saturating_add(i64::try_from(age.whole_milliseconds()).unwrap_or(i64::MAX)))
        }
        None => parsed
            .expires_datetime()
            .map(|at| (at.unix_timestamp_nanos() / 1_000_000) as i64),
    };
    Some(Replied {
        cookie: Cookie {
            name: parsed.name().to_owned(),
            value: parsed.value().to_owned(),
            domain,
            path,
            secure: parsed.secure() == Some(true),
            expires,
        },
        removed: expires.is_some_and(|at| at <= now),
    })
}

/// A body as the wire sent it, from `Http::wire`.
pub struct Wire {
    body: Vec<u8>,
    gzipped: bool,
}
impl Wire {
    /// Response body bytes before decompression, excluding HTTP headers.
    pub fn encoded_len(&self) -> usize {
        self.body.len()
    }

    /// Its text within `limit` bytes, decoded when it came gzipped, as strict as `json_text`.
    /// Decoding takes a core: a reader on the threads serving requests hands it to a blocking
    /// one.
    pub fn into_text(self, limit: usize) -> std::result::Result<String, Refusal> {
        self.into_parts(limit).map(|(text, _)| text)
    }
    /// Its text as `into_text` reads it, and the body it came as when that was gzipped and
    /// inflates to exactly that text: what keeps a large response compressed needs its text
    /// only to check it. A body that opens with a byte-order mark, which the text drops, is
    /// not handed back, nor one longer than its text.
    pub fn into_parts(
        self,
        limit: usize,
    ) -> std::result::Result<(String, Option<Vec<u8>>), Refusal> {
        if !self.gzipped {
            if self.body.len() > limit {
                return Err(Refusal::Unreadable("http_too_large"));
            }
            return Ok((utf8(self.body)?, None));
        }
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(self.body.as_slice())
            .take(limit as u64 + 1)
            .read_to_end(&mut decoded)
            .map_err(|_| Refusal::Unreadable("http_encoding"))?;
        if decoded.len() > limit {
            return Err(Refusal::Unreadable("http_too_large"));
        }
        // Nor is one longer than its text, as bytes after its first member would make it:
        // what is kept is then never more than the text a caller counts against its budget.
        let kept = !decoded.starts_with("\u{feff}".as_bytes()) && self.body.len() <= decoded.len();
        Ok((utf8(decoded)?, kept.then_some(self.body)))
    }
}

pub struct Http {
    client: Client,
    hosts: Hosts,
    origin: String,
    /// How many of the browser's cookies its requests carry.
    cookies: usize,
    /// The session it began with and the cookies its replies set since: none for a client
    /// that carries no session (`detached`).
    session: Option<(SignedIn, Arc<Carried>)>,
}
/// What a provider's own API answered, from `Http::answer`.
pub struct Answer {
    pub status: u16,
    /// Its JSON text; empty when it sent none.
    pub body: String,
    headers: reqwest::header::HeaderMap,
}
impl Answer {
    /// One of its headers, when it sent it as text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}
pub struct Download {
    pub body: Option<Vec<u8>>,
    pub etag: Option<String>,
    pub modified_at: Option<i64>,
}
impl Http {
    /// A client that carries nothing of a browser's session: no cookies, user agent or
    /// referer. It reaches only `hosts`, or the local stand-in when `origin` is one.
    pub fn detached(origin: &str, hosts: &'static RequestHosts) -> Result<Self> {
        let url = Url::parse(origin).map_err(|_| Error::new("egress_denied", 403))?;
        let hosts = if url.host_str() == Some(FIXTURE) {
            Hosts::Fixture(url.port().ok_or_else(|| Error::new("egress_denied", 403))?)
        } else {
            Hosts::Provider(hosts)
        };
        let mut client = Client::builder().redirect(Policy::none()).no_proxy();
        if !hosts.http2() {
            client = client.http1_only().no_gzip();
        }
        let client = client
            .dns_resolver(Arc::new(Resolver(hosts)))
            .https_only(!matches!(hosts, Hosts::Fixture(_)))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| Error::new("browser_unavailable", 503))?;
        Ok(Self {
            client,
            hosts,
            origin: origin.into(),
            cookies: 0,
            session: None,
        })
    }
    pub async fn download(
        &self,
        url: &str,
        etag: Option<&str>,
        limit: usize,
    ) -> std::result::Result<Download, Refusal> {
        let mut request = self
            .client
            .get(self.target(url)?)
            .timeout(Duration::from_secs(60));
        if let Some(etag) = etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        let mut response = request.send().await.map_err(|_| Refusal::Unavailable)?;
        let status = response.status();
        if status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error() {
            return Err(Refusal::Unavailable);
        }
        if status == StatusCode::FORBIDDEN {
            return Err(Refusal::Unreadable("http_download_expired"));
        }
        if status != StatusCode::OK && status != StatusCode::NOT_MODIFIED {
            return Err(Refusal::Unreadable("http_download_refused"));
        }
        let header = |name| {
            response
                .headers()
                .get(name)
                .and_then(|h| h.to_str().ok())
                .map(str::to_owned)
        };
        let etag = header(reqwest::header::ETAG).filter(|e| e.len() <= 256);
        let modified_at = header(reqwest::header::LAST_MODIFIED).and_then(|date| http_date(&date));
        if status == StatusCode::NOT_MODIFIED {
            return Ok(Download {
                body: None,
                etag,
                modified_at,
            });
        }
        if response.content_length().is_some_and(|n| n > limit as u64) {
            return Err(Refusal::Unreadable("http_body_too_large"));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Refusal::Unavailable)? {
            append_within(&mut body, &chunk, limit, "http_body_too_large")?;
        }
        Ok(Download {
            body: Some(body),
            etag,
            modified_at,
        })
    }
    /// The browser's session for the provider at `origin`, one of its `hosts`: its
    /// cookies and user agent, nothing else.
    pub async fn signed_in(
        browser: &browseros::Session,
        origin: &str,
        hosts: &'static RequestHosts,
    ) -> Result<Self> {
        Self::carrying(&SignedIn::of(browser, origin, hosts).await?, hosts, true)
    }
    /// A client carrying `session`, as `signed_in` makes one of a browser's: the session a
    /// sign-in saved for a job that reads with no browser.
    pub fn of_session(session: &SignedIn, hosts: &'static RequestHosts) -> Result<Self> {
        Self::carrying(session, hosts, true)
    }
    /// A client carrying `session` as `signed_in` makes one, but handing bodies back as the
    /// wire sent them, for a reader that asks for gzip with `wire` and decodes them itself.
    pub fn with_session(session: &SignedIn, hosts: &'static RequestHosts) -> Result<Self> {
        Self::carrying(session, hosts, false)
    }
    /// A client as `with_session` makes one, of the session this one carries: a cookie a reply
    /// to either sets, both send from then on, and `session` answers of both.
    pub fn sharing_session(&self) -> Result<Self> {
        let (session, jar) = self
            .session
            .as_ref()
            .ok_or_else(|| Error::new("browser_unavailable", 503))?;
        Self::sending(
            session.clone(),
            jar.clone(),
            self.cookies,
            self.hosts,
            false,
        )
    }
    fn carrying(session: &SignedIn, hosts: &'static RequestHosts, decoded: bool) -> Result<Self> {
        let hosts = Hosts::of(&session.origin, hosts)?;
        let scheme = if matches!(hosts, Hosts::Fixture(_)) {
            "http"
        } else {
            "https"
        };
        let jar = Jar::default();
        let mut carried = 0;
        let now = crate::db::now();
        for cookie in &session.cookies {
            let host = cookie.domain.trim_start_matches('.');
            if !hosts.cookie(host) || cookie.expired(now) {
                continue;
            }
            let Ok(url) = Url::parse(&format!("{scheme}://{host}/")) else {
                continue;
            };
            let mut line = format!("{}={}; Path={}", cookie.name, cookie.value, cookie.path);
            if cookie.domain.starts_with('.') {
                line.push_str(&format!("; Domain={host}"));
            }
            if cookie.secure {
                line.push_str("; Secure");
            }
            // The jar stops sending it as the browser would have.
            if let Some(at) = cookie.expires {
                line.push_str(&format!("; Max-Age={}", (at - now) / 1000));
            }
            jar.add_cookie_str(&line, &url);
            carried += 1;
        }
        let jar = Arc::new(Carried {
            jar,
            set: Mutex::default(),
        });
        Self::sending(session.clone(), jar, carried, hosts, decoded)
    }
    /// A client of `session` that sends the cookies `jar` holds, `cookies` of them the
    /// session's own.
    fn sending(
        session: SignedIn,
        jar: Arc<Carried>,
        cookies: usize,
        hosts: Hosts,
        decoded: bool,
    ) -> Result<Self> {
        let mut client = Client::builder()
            .cookie_provider(jar.clone())
            .redirect(Policy::none())
            .no_proxy();
        // HTTP/2 only where the provider's hosts ask for it, never for the local stand-in.
        if !hosts.http2() {
            client = client.http1_only();
        }
        // Compressed only over HTTP/2, and decoded here unless the reader decodes itself.
        if !hosts.http2() || !decoded {
            client = client.no_gzip();
        }
        let client = client
            .dns_resolver(Arc::new(Resolver(hosts)))
            .https_only(!matches!(hosts, Hosts::Fixture(_)))
            .connect_timeout(Duration::from_secs(10))
            .user_agent(&session.user_agent)
            .build()
            .map_err(|_| Error::new("browser_unavailable", 503))?;
        Ok(Self {
            client,
            hosts,
            origin: session.origin.clone(),
            cookies,
            session: Some((session, jar)),
        })
    }
    /// Whether the browser held any cookie of the provider's for its requests: one that
    /// never signed in, or whose session was cleared, holds none.
    pub fn carries_cookies(&self) -> bool {
        self.cookies > 0
    }
    /// The session it carries as its replies have left it: the cookies it began with, each
    /// one a reply set since in its place, and none a reply removed. None for a client that
    /// carries no session.
    pub fn session(&self) -> Option<SignedIn> {
        let (began, carried) = self.session.as_ref()?;
        let mut session = began.clone();
        for Replied { cookie, removed } in carried.set.lock().ok()?.iter() {
            if !self.hosts.cookie(cookie.domain.trim_start_matches('.')) {
                continue;
            }
            session.cookies.retain(|kept| !kept.same(cookie));
            if !removed {
                session.cookies.push(cookie.clone());
            }
        }
        Some(session)
    }
    fn target(&self, value: &str) -> std::result::Result<Url, Refusal> {
        Url::parse(value)
            .ok()
            .filter(|url| self.hosts.allows(url))
            .ok_or(Refusal::Unreadable("http_egress_denied"))
    }
    /// A body of the expected type, within the size a tab would accept.
    async fn body(response: Response, kind: &str) -> std::result::Result<String, Refusal> {
        Self::body_within(response, kind, LIMIT)
            .await
            .map_err(|error| error.refusal)
    }
    /// A body of the expected type, within `limit` bytes, refused with the response's status
    /// and, when the provider throttled it, the delay it asked for.
    async fn body_within(
        response: Response,
        kind: &str,
        limit: usize,
    ) -> std::result::Result<String, WireError> {
        if let Some(unavailable) = WireError::unavailable(&response) {
            return Err(unavailable);
        }
        let status = response.status();
        let failed = |refusal| WireError::of(status, refusal);
        if status.is_redirection()
            || [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status)
        {
            return Err(failed(Refusal::Unreadable("http_signed_out")));
        }
        if status != StatusCode::OK {
            return Err(failed(unexpected(status, "http_status")));
        }
        let bytes = Self::bytes(response, kind, limit).await.map_err(failed)?;
        utf8(bytes).map_err(failed)
    }
    /// An answer's bytes as they came, when it is of type `kind` and within `limit`.
    async fn bytes(
        mut response: Response,
        kind: &str,
        limit: usize,
    ) -> std::result::Result<Vec<u8>, Refusal> {
        let expected = response
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case(kind));
        if !expected {
            return Err(Refusal::Unreadable("http_content_type"));
        }
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(Refusal::Unreadable("http_too_large"));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Refusal::Unavailable)? {
            append_within(&mut bytes, &chunk, limit, "http_too_large")?;
        }
        Ok(bytes)
    }
    /// Sends `body` with `headers` as a page at the session's origin would, and answers
    /// the JSON text that comes back, within the size a tab accepts. A target outside the
    /// provider's hosts fails `egress_denied`; no usable answer, `provider_unavailable`.
    pub async fn post(
        &self,
        url: &str,
        headers: &Map<String, Value>,
        body: String,
        timeout: Duration,
    ) -> Result<String> {
        let target = self
            .target(url)
            .map_err(|_| Error::new("egress_denied", 403))?;
        let mut request = self
            .client
            .post(target)
            .timeout(timeout)
            .header("Origin", &self.origin)
            .header("Referer", format!("{}/", self.origin))
            .body(body);
        for (key, value) in headers {
            request = request.header(key, value.as_str().unwrap_or(""));
        }
        let response = request
            .send()
            .await
            .map_err(|_| Error::new("provider_unavailable", 502))?;
        Self::body(response, "application/json")
            .await
            .map_err(|_| Error::new("provider_unavailable", 502))
    }
    /// A JSON document within `limit` bytes, as a tab's `fetch` of it would receive.
    pub async fn json(
        &self,
        url: &str,
        referer: &str,
        limit: usize,
    ) -> std::result::Result<Value, Refusal> {
        self.json_with_status(url, referer, limit)
            .await
            .map_err(|error| error.refusal)
    }
    /// A JSON document as `json` reads it, refused with the response's status and the delay
    /// a throttle asked for: a reader that waits out a provider's throttling tells it apart.
    pub async fn json_with_status(
        &self,
        url: &str,
        referer: &str,
        limit: usize,
    ) -> std::result::Result<Value, WireError> {
        let text = self.json_text(url, &[], referer, limit).await?;
        serde_json::from_str(&text).map_err(|_| Refusal::Unreadable("http_not_json").into())
    }
    /// A JSON document's text within `limit` bytes, unparsed, sent with `headers` as well:
    /// those a page signed this exact address with, which its own request would carry.
    /// Refused as `json_with_status` refuses.
    pub async fn json_text(
        &self,
        url: &str,
        headers: &[(String, String)],
        referer: &str,
        limit: usize,
    ) -> std::result::Result<String, WireError> {
        let target = self.target(url)?;
        let mut request = self
            .client
            .get(target)
            .timeout(Duration::from_secs(60))
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", referer);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|_| Refusal::Unavailable)?;
        Self::body_within(response, "application/json", limit).await
    }
    /// A GET of `url`, sent with `headers` as well, that asks for gzip and answers the body
    /// as the wire sent it, within `limit` bytes as sent. `kind` is the type it must be,
    /// `application/json` or `text/html`, asked for as a tab asks. Unlike the reads above,
    /// it refuses a redirect as `http_redirected` and a 401 or 403 as `http_refused`, so a
    /// reader signing its own requests tells a session that ended from a signature refused.
    pub async fn wire(
        &self,
        url: &str,
        kind: &str,
        headers: &[(String, String)],
        referer: &str,
        limit: usize,
    ) -> std::result::Result<Wire, WireError> {
        let target = self.target(url)?;
        let accept = if kind == "text/html" {
            "text/html,application/xhtml+xml"
        } else {
            "application/json, text/plain, */*"
        };
        let mut request = self
            .client
            .get(target)
            .timeout(Duration::from_secs(60))
            .header("Accept", accept)
            .header("Accept-Encoding", "gzip")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", referer);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|_| Refusal::Unavailable)?;
        Self::read_wire(response, kind, limit).await
    }
    /// A JSON POST to `url`, sent with `headers` and `Origin`, asking for gzip and answering
    /// the body as the wire sent it, with the same refusal and throttle status handling as `wire`.
    pub async fn post_wire(
        &self,
        url: &str,
        body: String,
        headers: &[(String, String)],
        referer: &str,
        limit: usize,
    ) -> std::result::Result<Wire, WireError> {
        let target = self.target(url)?;
        let mut request = self
            .client
            .post(target)
            .timeout(Duration::from_secs(60))
            .header("Accept", "application/json, text/plain, */*")
            .header("Accept-Encoding", "gzip")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Content-Type", "application/json")
            .header("Origin", &self.origin)
            .header("Referer", referer)
            .body(body);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|_| Refusal::Unavailable)?;
        Self::read_wire(response, "application/json", limit).await
    }
    async fn read_wire(
        response: Response,
        kind: &str,
        limit: usize,
    ) -> std::result::Result<Wire, WireError> {
        if let Some(unavailable) = WireError::unavailable(&response) {
            return Err(unavailable);
        }
        let status = response.status();
        let failed = |refusal| WireError::of(status, refusal);
        if status.is_redirection() {
            return Err(failed(Refusal::Unreadable("http_redirected")));
        }
        if [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status) {
            return Err(failed(Refusal::Unreadable("http_refused")));
        }
        if status != StatusCode::OK {
            return Err(failed(unexpected(status, "http_status")));
        }
        let gzipped = match response
            .headers()
            .get(CONTENT_ENCODING)
            .map(|v| v.to_str().map(str::trim))
        {
            None => false,
            Some(Ok(encoding)) if encoding.eq_ignore_ascii_case("identity") => false,
            Some(Ok(encoding)) if encoding.eq_ignore_ascii_case("gzip") => true,
            Some(_) => return Err(failed(Refusal::Unreadable("http_encoding"))),
        };
        Ok(Wire {
            body: Self::bytes(response, kind, limit).await.map_err(failed)?,
            gzipped,
        })
    }
    /// The header that signs a request to a provider's own API with a key and its secret, as
    /// HTTP Basic authentication carries them.
    pub fn basic(key: &str, secret: &str) -> (String, String) {
        use base64::Engine;
        let pair = base64::engine::general_purpose::STANDARD.encode(format!("{key}:{secret}"));
        ("Authorization".into(), format!("Basic {pair}"))
    }
    /// What the provider's own API answers a GET of `url` sent with `headers`, whatever its
    /// status, with its JSON text within `limit` when it sent any: a reader of an API tells
    /// its refusals apart by their status. Throttled, failing or unreachable is `Unavailable`,
    /// and a redirect is refused as `http_redirected`; refused, it carries the response's
    /// status and the delay a throttle asked for, as `wire` does.
    pub async fn answer(
        &self,
        url: &str,
        headers: &[(String, String)],
        limit: usize,
    ) -> std::result::Result<Answer, WireError> {
        let target = self.target(url)?;
        let mut request = self
            .client
            .get(target)
            .timeout(Duration::from_secs(60))
            .header("Accept", "application/json");
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.map_err(|_| Refusal::Unavailable)?;
        if let Some(unavailable) = WireError::unavailable(&response) {
            return Err(unavailable);
        }
        let status = response.status();
        let failed = |refusal| WireError::of(status, refusal);
        if status.is_redirection() {
            return Err(failed(Refusal::Unreadable("http_redirected")));
        }
        let headers = response.headers().clone();
        let json = headers
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.split(';').next())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json"));
        let body = if json {
            let bytes = Self::bytes(response, "application/json", limit).await;
            bytes.and_then(utf8).map_err(failed)?
        } else {
            String::new()
        };
        Ok(Answer {
            status: status.as_u16(),
            body,
            headers,
        })
    }
    /// Where `url` redirects, as a tab following it would go next: for an address the
    /// provider answers with the place a file is served from. The redirect itself is not
    /// followed; its target is the caller's to check. Refused, it carries the response's
    /// status and the delay a throttle asked for, as `wire` does.
    pub async fn location(&self, url: &str, referer: &str) -> std::result::Result<Url, WireError> {
        let target = self.target(url)?;
        let response = self
            .client
            .get(target.clone())
            .timeout(Duration::from_secs(30))
            .header("Accept", "image/avif,image/webp,image/*,*/*;q=0.8")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", referer)
            .send()
            .await
            .map_err(|_| Refusal::Unavailable)?;
        if let Some(unavailable) = WireError::unavailable(&response) {
            return Err(unavailable);
        }
        let status = response.status();
        let failed = |refusal| WireError::of(status, refusal);
        if [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN].contains(&status) {
            return Err(failed(Refusal::Unreadable("http_signed_out")));
        }
        if !status.is_redirection() {
            return Err(failed(unexpected(status, "http_not_redirected")));
        }
        response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .filter(|value| value.len() <= 4096)
            .and_then(|value| target.join(value).ok())
            .ok_or_else(|| failed(Refusal::Unreadable("http_location_invalid")))
    }
    /// One timecard page's HTML, as a tab's `fetch` of it would receive.
    pub async fn page(&self, url: &str, referer: &str) -> std::result::Result<String, Refusal> {
        let target = self.target(url)?;
        let response = self
            .client
            .get(target)
            .timeout(Duration::from_secs(30))
            .header("Accept", "text/html,application/xhtml+xml")
            .header("Accept-Language", "en-US,en;q=0.9")
            .header("Referer", referer)
            .send()
            .await
            .map_err(|_| Refusal::Unavailable)?;
        Self::body(response, "text/html").await
    }
}

/// Refuse an oversized chunk, as `too_large`, before copying it into the retained body.
fn append_within(
    bytes: &mut Vec<u8>,
    chunk: &[u8],
    limit: usize,
    too_large: &'static str,
) -> std::result::Result<(), Refusal> {
    if bytes
        .len()
        .checked_add(chunk.len())
        .is_none_or(|n| n > limit)
    {
        return Err(Refusal::Unreadable(too_large));
    }
    bytes.extend_from_slice(chunk);
    Ok(())
}

/// Text as `TextDecoder('utf-8', {fatal: true})` reads it: strict, a leading BOM dropped.
fn utf8(bytes: Vec<u8>) -> std::result::Result<String, Refusal> {
    let text = String::from_utf8(bytes).map_err(|_| Refusal::Unreadable("http_encoding"))?;
    Ok(match text.strip_prefix('\u{feff}') {
        Some(rest) => rest.to_owned(),
        None => text,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/browser/http.rs"]
mod tests;
