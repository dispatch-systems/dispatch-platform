use super::*;
use super::{known_browsers, notices::Change};
use crate::Changes;
impl Store {
    /// Counts a password tried for `email` in `dsp`'s directory, or the platform's: an
    /// account's attempts are its directory's, so the same address elsewhere is untouched. A
    /// preview counts none (`unlimited_sign_in`).
    pub fn password_attempt(&self, dsp: Option<&str>, email: &str, ip: &str) -> Result<()> {
        if self.config.unlimited_sign_in {
            return Ok(());
        }
        self.throttle_ip(
            "login-ip",
            ip,
            self.config.security.password_ip_attempts,
            self.config.security.password_window_seconds * 1000,
        )?;
        self.throttle(
            &attempts_key(dsp, email),
            self.config.security.password_account_attempts,
            self.config.security.password_window_seconds * 1000,
        )
    }
    /// Notes in the audit log that `email`'s account in `scope`'s directory, or the platform's,
    /// which signs in at `site`, was locked out by its own limit on passwords tried, in the turn
    /// that refused it, once a window: the first refusal of the window marks its count past the
    /// limit, which the window's reset clears. Nothing for an address no account here has, or for
    /// a refusal by the limit of the address the passwords came from.
    pub(super) fn note_lockout(&self, email: &str, scope: Option<&str>, site: &Site) -> Result<()> {
        let directory = self.directory(scope)?;
        let Some(row) = standing(&directory, "email", email, scope)? else {
            return Ok(());
        };
        drop(directory);
        let account = Account {
            user: row.user,
            scope: scope.map(str::to_owned),
            site: site.clone(),
        };
        // The mark and the event commit together: a note that fails leaves the next refusal
        // of the window to note it.
        self.platform.transaction(|| {
            let first = self.platform.exec(
                "UPDATE throttle SET count=count+1 WHERE key=? AND count=?",
                params![
                    crypto::sha(attempts_key(scope, email)),
                    self.config.security.password_account_attempts
                ],
            )? == 1;
            if !first {
                return Ok(());
            }
            self.audit_account(&account, "account.locked_out", "")
        })
    }
    /// Notes in the audit log a wrong password tried for `account`: nothing once its DSP is
    /// gone, as one deleted while the password was checked.
    pub(super) fn note_wrong_password(&self, account: &Account) -> Result<()> {
        if let Some(dsp) = &account.scope
            && self
                .platform
                .one("SELECT 1 FROM dsps WHERE id=?", [dsp])?
                .is_none()
        {
            return Ok(());
        }
        self.audit_account(account, "account.sign_in_failed", "")
    }
    pub fn throttle(&self, key: &str, max: i64, window: i64) -> Result<()> {
        self.platform
            .transaction(|| self.reserve_quota(key, max, window))
    }
    pub fn throttle_ip(&self, namespace: &str, ip: &str, max: i64, window: i64) -> Result<()> {
        self.throttle(&format!("{namespace}:{}", quota_ip(ip)), max, window)
    }
    // Called under the invitation transaction, so failed issuance releases the reservation.
    pub(super) fn reserve_quota(&self, key: &str, max: i64, window: i64) -> Result<()> {
        let namespace = key.split(':').next().unwrap_or("unknown");
        ensure(
            !namespace.is_empty()
                && namespace.len() <= 32
                && namespace
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte == b'-'),
            "invalid_throttle_key",
            500,
        )?;
        let key = crypto::sha(key);
        self.platform
            .exec("DELETE FROM throttle WHERE reset_at<?", [now()])?;
        let row: Option<(i64,)> = self
            .platform
            .one_as("SELECT count FROM throttle WHERE key=?", [&key])?;
        ensure(row.as_ref().map_or(0, |r| r.0) < max, "rate_limited", 429)?;
        let known = row.is_some();
        if !known {
            // High-cardinality input must not fill a global table and lock out every unrelated
            // throttle. Retain frequently hit keys; evict a low-use key within the noisy
            // namespace first, then globally if legacy rows already exceed the new bound.
            if self.platform.count(
                "SELECT count(*) FROM throttle WHERE namespace=?",
                [namespace],
            )? >= 4096
            {
                self.platform.exec(
                    "DELETE FROM throttle WHERE key=(SELECT key FROM throttle WHERE namespace=? \
                     ORDER BY count ASC,reset_at ASC,key ASC LIMIT 1)",
                    [namespace],
                )?;
            }
            if self.platform.count("SELECT count(*) FROM throttle", [])? >= 32768 {
                self.platform.exec(
                    "DELETE FROM throttle WHERE key=(SELECT key FROM throttle \
                     ORDER BY count ASC,reset_at ASC,key ASC LIMIT 1)",
                    [],
                )?;
            }
        }
        self.platform.exec(
            "INSERT INTO throttle(key,count,reset_at,namespace) VALUES (?,1,?,?) \
             ON CONFLICT(key) DO UPDATE SET count=count+1,namespace=excluded.namespace",
            params![key, now() + window, namespace],
        )?;
        Ok(())
    }
    /// The session `raw` names at the address the request came to, kept in that address's
    /// directory: the platform's at the admin's, for its owners, and a DSP's own at its
    /// address, for the people it still has. Anywhere else it reads as signed out, as a
    /// removed member's does.
    pub fn authenticate(&self, raw: &str, site: &Site) -> Result<Auth> {
        let auth = |user, scope| Auth {
            account: Account {
                user,
                scope,
                site: site.clone(),
            },
            hash: crypto::sha(raw),
            csrf: crypto::sign(&self.key, &format!("csrf:{raw}")),
            raw: raw.into(),
            preview: None,
        };
        if raw.starts_with(super::browser::PREFIX) || raw.starts_with(super::browser::WRITE_PREFIX)
        {
            return Ok(auth(super::browser::identity(self, raw, site)?, None));
        }
        if raw.starts_with(crate::support::browser::PREFIX) {
            let (id, scope) = crate::support::browser::identity(self, raw, site)?;
            let directory = self.directory(scope.as_deref())?;
            let row = standing(&directory, "id", &id, scope.as_deref())?
                .ok_or_else(|| Error::new("sign_in_required", 401))?;
            return Ok(auth(row.user, scope));
        }
        ensure(
            raw.len() == 43
                && raw
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'),
            "sign_in_required",
            401,
        )?;
        let scope = self
            .site_directory(site)?
            .ok_or_else(|| Error::new("sign_in_required", 401))?;
        let directory = self.directory(scope.as_deref())?;
        let user: PublicUser = directory
            .one_as(SESSION_USER, params![crypto::sha(raw), now()])?
            .ok_or_else(|| Error::new("sign_in_required", 401))?;
        ensure(
            admitted(&directory, &user, scope.as_deref())?,
            "sign_in_required",
            401,
        )?;
        Ok(auth(user, scope))
    }
    pub fn context(&self, a: &Auth, id: &str, permission: &str) -> Result<Context> {
        // At a DSP's address, no other DSP exists.
        if let Some(scope) = &a.scope {
            ensure(scope == id, "permission_denied", 403)?;
        }
        // An ordinary member learns whether they belong to a DSP, never whether a
        // caller-supplied DSP id exists. Resolve their grant first so an absent DSP
        // and an existing DSP outside their membership have the same answer.
        let (dsp, mut grant) = if !a.user.platform_owner {
            let grant = self
                .grant(&a.user.id, id)?
                .ok_or_else(|| Error::new("permission_denied", 403))?;
            (self.find_dsp(id)?, grant)
        } else {
            // Platform owners may distinguish DSPs, and historically resolve the
            // DSP before a preview role. Preserve that 404/409 ordering.
            let dsp = self.find_dsp(id)?;
            let grant = if let Some(role) = &a.preview {
                // A previewed role that was deleted reads as a stale view, so the
                // dashboard reopens the DSP rather than showing a denial.
                self.find_role(id, role)?
                    .ok_or_else(|| Error::new("dsp_view_expired", 409))?
                    .into()
            } else {
                crate::tenancy::roles::Grant {
                    id: "platform_owner".to_owned(),
                    name: "Platform owner".to_owned(),
                    owner: true,
                    permissions: crate::tenancy::roles::all(),
                }
            };
            (dsp, grant)
        };
        // The platform owner's own view sees what is hidden from the DSP; everyone else,
        // its owners and a role a platform owner looks through included, only what is shown,
        // and what is in beta there only if they are one of its beta testers, who hold all of
        // it as well as what their role holds.
        let stored = self.stored_features(&dsp)?;
        let features = if a.user.platform_owner && a.preview.is_none() {
            stored.features()
        } else {
            let tester = !a.user.platform_owner && self.beta_tester(&dsp.id, &a.user.id)?;
            let features = stored.shown(tester);
            if tester {
                let beta = stored.beta_permissions(&features);
                grant.permissions = crate::tenancy::roles::with(&grant.permissions, &beta);
            }
            features
        };
        let acting = match self.acting_member(a, &dsp.id)? {
            Some(person) => person,
            None if a.user.platform_owner => a.user.as_support(),
            None => a.user.clone(),
        };
        let c = Context {
            auth: a.clone(),
            acting,
            dsp,
            role: grant.id,
            role_name: grant.name,
            owner: grant.owner,
            permissions: grant.permissions,
            features,
        };
        ensure(c.allows(permission), "permission_denied", 403)?;
        ensure(c.dsp.status == DspStatus::Active, "dsp_unavailable", 409)?;
        ensure(
            c.dsp.environment == self.config.environment,
            "environment_mismatch",
            403,
        )?;
        Ok(c)
    }
    // A previewed role rides in the token so every request rebuilds the same
    // access; the signature covers it, so it cannot be swapped for another. It covers who is
    // acting too, where that is not the session's own account, so a view opened before a link
    // was made or ended is stale, and the dashboard opens the DSP again as who acts there now.
    pub fn view_token(&self, c: &Context) -> String {
        let acting = if c.linked() {
            format!(":{}", c.acting.id)
        } else {
            String::new()
        };
        format!(
            "{}.{}{}",
            c.dsp.id,
            c.auth
                .preview
                .as_ref()
                .map_or_else(String::new, |role| format!("{role}.")),
            crypto::sign(
                &self.key,
                &format!(
                    "view:{}:{}:{}:{}{acting}",
                    c.auth.hash, c.dsp.id, c.dsp.revision, c.role
                )
            )
        )
    }
    pub fn from_view(&self, a: &Auth, token: &str, permission: &str) -> Result<Context> {
        ensure(
            !token.is_empty() && token.len() < 200,
            "dsp_view_required",
            403,
        )?;
        // A stale view is reported before a missing permission so a member whose
        // role just changed reopens the DSP instead of seeing a denial.
        let parts: Vec<_> = token.split('.').collect();
        let a = Auth {
            preview: (parts.len() == 3).then(|| parts[1].to_owned()),
            ..a.clone()
        };
        let c = self.context(&a, parts[0], crate::tenancy::roles::ACCESS)?;
        ensure(
            crypto::equal(&self.view_token(&c), token),
            "dsp_view_expired",
            409,
        )?;
        ensure(c.allows(permission), "permission_denied", 403)?;
        Ok(c)
    }
    /// Whether `user`, acting at `dsp` from a session at `site`, would hold `permission` there
    /// now, for work done for them without a request of theirs: the account that signs in for
    /// them active in the directory `site` signs in against and admitted there, and its access
    /// built as a session acting at `dsp` has it, as `user`, with the DSP's features as shown to
    /// them and the DSP active. The account is their own, or at the platform's address the
    /// platform owner's whose link to `dsp` they are.
    pub fn may(&self, user: &str, site: &Site, dsp: &str, permission: &str) -> Result<bool> {
        let Some(scope) = self.site_directory(site)? else {
            return Ok(false);
        };
        let linked = match scope {
            None => self.link_owner(dsp, user)?,
            Some(_) => None,
        };
        let account = linked.as_deref().unwrap_or(user);
        let directory = self.directory(scope.as_deref())?;
        let Some(row) = standing(&directory, "id", account, scope.as_deref())? else {
            return Ok(false);
        };
        let a = Auth {
            account: Account {
                user: row.user,
                scope,
                site: site.clone(),
            },
            hash: String::new(),
            csrf: String::new(),
            raw: String::new(),
            preview: None,
        };
        match self.context(&a, dsp, permission) {
            Ok(c) => Ok(c.acting.id == user),
            // Refused as a session of theirs would be.
            Err(error) if error.status < 500 => Ok(false),
            Err(error) => Err(error),
        }
    }
    pub fn revalidate(&self, c: &Context, permission: &str) -> Result<Context> {
        let a = Auth {
            preview: c.auth.preview.clone(),
            ..self.authenticate(&c.auth.raw, &c.auth.site)?
        };
        let fresh = self.context(&a, &c.dsp.id, permission)?;
        ensure(
            fresh.dsp.revision == c.dsp.revision
                && fresh.acting.id == c.acting.id
                && fresh.role == c.role
                && fresh.permissions == c.permissions
                && fresh.features == c.features,
            "dsp_view_expired",
            409,
        )?;
        Ok(fresh)
    }
}

/// Where the passwords tried for `email` in `dsp`'s directory, or the platform's, are counted.
fn attempts_key(dsp: Option<&str>, email: &str) -> String {
    format!(
        "login:email:{}{}",
        dsp.map_or(String::new(), |dsp| format!("{dsp}:")),
        email.to_lowercase()
    )
}

fn quota_ip(value: &str) -> String {
    match value.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V6(ip)) => {
            if let Some(ip) = ip.to_ipv4_mapped() {
                return ip.to_string();
            }
            let [a, b, c, d, ..] = ip.segments();
            format!("{a:x}:{b:x}:{c:x}:{d:x}::/64")
        }
        Ok(ip) => ip.to_string(),
        // The request boundary normally supplies a parsed address. Keeping an invalid value
        // in one fixed bucket is safer than letting malformed variants evade the quota.
        Err(_) => "invalid".into(),
    }
}
impl crate::State {
    /// Signs in with `email` and `password` at `site`, from the browser whose cookie of the
    /// accounts it knows is `browser`: the session's token, and that cookie as it is now. A
    /// refusal answers no sooner than a refusal of an address with no account does, its audit
    /// event written by then.
    pub async fn login(
        self: &std::sync::Arc<Self>,
        sign_in: SignIn,
        lifetime: SessionLifetime,
        site: Site,
    ) -> Result<SignedIn> {
        let started = std::time::Instant::now();
        let signed = self.sign_in(sign_in, lifetime, site).await;
        if signed.is_err() {
            super::refused_after(started).await?;
        }
        signed
    }
    async fn sign_in(
        self: &std::sync::Arc<Self>,
        sign_in: SignIn,
        lifetime: SessionLifetime,
        site: Site,
    ) -> Result<SignedIn> {
        let SignIn {
            email,
            password,
            ip,
            user_agent,
            browser,
        } = sign_in;
        let permit = self
            .password_slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Error::new("login_busy", 429))?;
        let at = site.clone();
        // An account another directory keeps, or one this one no longer admits, is as unknown
        // here as a missing one, and takes as long to refuse.
        let read = self
            .write(Changes::Nothing, move |db| {
                db.ensure_site_enabled(&at)?;
                let Some(scope) = db.site_directory(&at)? else {
                    db.password_attempt(None, &email, &ip)?;
                    return Ok((None, None));
                };
                // Refused by the account's own limit, the lockout is noted in this same turn, so
                // its window can't end, nor be cleared, before it is.
                if let Err(error) = db.password_attempt(scope.as_deref(), &email, &ip) {
                    if error.is(Code::RateLimited) {
                        noted(db.note_lockout(&email, scope.as_deref(), &at));
                    }
                    return Err(error);
                }
                let directory = db.directory(scope.as_deref())?;
                let row = known(&directory, "email", &email, scope.as_deref())?;
                Ok((Some(scope), row))
            })
            .await;
        let (scope, row) = read?;
        let value = row.clone();
        let valid = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            static DUMMY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
            let encoded = if let Some(ref row) = value {
                &row.password
            } else {
                DUMMY.get_or_init(|| {
                    crypto::hash_password("a-long-dummy-password-for-timing")
                        .expect("password hashing")
                })
            };
            crypto::check_password(&password, encoded)
        })
        .await
        .map_err(|_| Error::new("login_failed", 500))?;
        if let (Some(scope), Some(row), false) = (&scope, &row, valid)
            && row.active()
        {
            let account = Account {
                user: row.user.clone(),
                scope: scope.clone(),
                site: site.clone(),
            };
            noted(
                self.write(Changes::Nothing, move |db| db.note_wrong_password(&account))
                    .await,
            );
        }
        let (Some(scope), Some(row)) = (scope, row.filter(|r| valid && r.active())) else {
            return Err(Error::new("invalid_login", 401));
        };
        self.write(Changes::Nothing, move |db| {
            // The DSP may have been disabled while the password was checked, its sessions ended.
            db.ensure_site_enabled(&site)?;
            let directory = db.directory(scope.as_deref())?;
            let current = standing(&directory, "id", &row.user.id, scope.as_deref())?;
            ensure(
                current.is_some_and(|current| current.version == row.version),
                "invalid_login",
                401,
            )?;
            let raw = crypto::token()?;
            let created_at = now();
            let device = device_label(&user_agent);
            let hash = crypto::sha(&raw);
            directory.transaction(|| {
                directory.exec("DELETE FROM sessions WHERE expires_at<?", [now()])?;
                directory.exec(
                    "INSERT INTO sessions VALUES (?,?,?,?,?)",
                    params![
                        hash,
                        row.user.id,
                        row.version,
                        created_at + lifetime.seconds() * 1000,
                        created_at
                    ],
                )?;
                directory.exec(
                    "INSERT INTO session_metadata(session_hash,device) VALUES (?,?)",
                    params![hash, device],
                )
            })?;
            let browser =
                known_browsers::recognize(&db.key, scope.as_deref(), &row.user.id, &browser)?;
            // Told of new browsers from the first sign-in since telling began, and of none
            // before it: every browser was new then.
            let told = directory.exec(
                "UPDATE users SET browser_notices_at=? WHERE id=? AND browser_notices_at IS NULL",
                params![created_at, row.user.id],
            )? == 0;
            drop(directory);
            let account = Account {
                user: row.user,
                scope,
                site,
            };
            db.audit_account(&account, "account.signed_in", "")?;
            if told && !browser.known {
                let change = Change::NewBrowser { device: &device };
                db.tell(&account, change);
            }
            Ok(SignedIn {
                session: raw,
                browser: browser.cookie,
            })
        })
        .await
    }
}

/// What signing in is given: the address and password, and of the browser they came from, its
/// address, its `User-Agent` and its cookie of the accounts it knows (`known_browsers`).
#[derive(Default)]
pub struct SignIn {
    pub email: String,
    pub password: String,
    pub ip: String,
    pub user_agent: String,
    pub browser: String,
}
/// A session's token, and the cookie of the accounts the browser knows, as it is now.
pub struct SignedIn {
    pub session: String,
    pub browser: String,
}

/// Reports a refused sign-in's audit note that couldn't be written: the refusal answers as it
/// would have.
pub(super) fn noted(note: Result<()>) {
    if let Err(error) = note {
        crate::foundation::observability::event(
            "error",
            "account.sign_in_note_failed",
            serde_json::json!({"error": error.code}),
        );
    }
}

/// The active account whose `column`, `id` or `email`, is `value` in `directory`, that of
/// `dsp`'s people or the platform's, while it admits them: who may be let in, or acted for.
pub(super) fn standing(
    directory: &Db,
    column: &str,
    value: &str,
    dsp: Option<&str>,
) -> Result<Option<UserRow>> {
    Ok(known(directory, column, value, dsp)?.filter(UserRow::active))
}

/// The account `standing` finds, active or not: signing in checks an inactive one's own
/// password before refusing it.
fn known(directory: &Db, column: &str, value: &str, dsp: Option<&str>) -> Result<Option<UserRow>> {
    Ok(match UserRow::find(directory, column, value)? {
        Some(row) if admitted(directory, &row.user, dsp)? => Some(row),
        _ => None,
    })
}

/// Whether `directory` admits `user`: the platform's its owners alone, whose every DSP is
/// theirs to open, and a DSP's own the people it still has.
fn admitted(directory: &Db, user: &PublicUser, dsp: Option<&str>) -> Result<bool> {
    Ok(match dsp {
        None => user.platform_owner,
        Some(dsp) => directory
            .one(
                "SELECT 1 FROM memberships WHERE user_id=? AND dsp_id=?",
                [user.id.as_str(), dsp],
            )?
            .is_some(),
    })
}

fn device_label(user_agent: &str) -> String {
    let browser = if user_agent.contains("Firefox/") {
        "Firefox"
    } else if user_agent.contains("Edg/") {
        "Edge"
    } else if user_agent.contains("Chrome/") || user_agent.contains("Chromium/") {
        "Chrome"
    } else if user_agent.contains("Safari/") {
        "Safari"
    } else {
        "Browser"
    };
    let system = if user_agent.contains("Android") {
        "Android"
    } else if user_agent.contains("iPhone") || user_agent.contains("iPad") {
        "iOS"
    } else if user_agent.contains("Windows") {
        "Windows"
    } else if user_agent.contains("Macintosh") || user_agent.contains("Mac OS") {
        "macOS"
    } else if user_agent.contains("Linux") {
        "Linux"
    } else {
        "unknown device"
    };
    format!("{browser} on {system}")
}

#[cfg(test)]
#[path = "../tests/backend/sessions.rs"]
mod device_tests;
