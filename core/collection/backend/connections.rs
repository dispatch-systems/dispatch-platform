//! Provider connection state, encrypted credentials, and cross-process account leases.
use crate::{
    Code, Error, Result,
    accounts::Context,
    collection::{
        api::types::{Connection, ConnectionCheck},
        browser::egress,
        registry::Provider,
    },
    db::{self, FromRow, Row, Store, iso},
    ensure,
    foundation::crypto,
};
use fs2::FileExt;
use rusqlite::params;
use serde_json::{Value, json};
use std::{fs::File, path::Path};

/// What a worker needs to know about a provider's connection before it collects.
pub(crate) struct ConnectionLease {
    pub enabled: bool,
    pub revision: i64,
    /// Whether its provider asked for a person, so only its owner's own sign-in goes on with it.
    pub left_to_owner: bool,
}
impl FromRow for ConnectionLease {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        let error: Option<String> = row.get("error")?;
        Ok(Self {
            enabled: row.get("enabled")?,
            revision: row.get("revision")?,
            left_to_owner: error.as_deref() == Some(Code::CaptchaRequired.as_str()),
        })
    }
}

/// What a DSP's connection said before a sign-in began.
pub(crate) struct Said {
    status: String,
    error: Option<String>,
    updated_at: String,
    /// What it last checked, as its settings keep it.
    checks: Value,
}

/// One account may be used by one provider browser at a time, across processes as well
/// as ordinary job scheduling. Dropping the file releases its lease.
fn credential_lease(root: &Path, dsp: &str, provider: Provider) -> Result<File> {
    ensure(db::identifier(dsp, "dsp_"), "invalid_dsp_id", 400)?;
    let directory = db::private_dir(&root.join("dsps").join(dsp).join("state/credential-leases"))?;
    let path = directory.join(format!("{}.lock", provider.id()));
    let file = db::lock_file(&path)?;
    file.try_lock_exclusive()
        .map_err(|_| Error::new("browser_capacity_busy", 429))?;
    Ok(file)
}

/// Where a DSP's settings keep what its connection to `provider` last checked.
fn checks_key(provider: Provider) -> String {
    format!("connection.checks.{}", provider.id())
}

impl Store {
    pub(crate) fn connection_lease(
        &self,
        dsp: &str,
        provider: Provider,
    ) -> Result<Option<ConnectionLease>> {
        self.collector(dsp, provider)?.one_as(
            "SELECT enabled,revision,error FROM connections WHERE provider=?",
            [provider.id()],
        )
    }
    /// The revision of the DSP's connection to `provider` while it's enabled; none while it's
    /// disabled or the DSP has none. Replacing its credentials or disabling it moves it on, so
    /// what was taken from a sign-in under one revision can be told stale under another.
    pub fn connection_revision(&self, id: &str, provider: Provider) -> Result<Option<i64>> {
        Ok(self
            .connection_lease(id, provider)?
            .filter(|lease| lease.enabled)
            .map(|lease| lease.revision))
    }
    /// `connection_revision` for a live reader, which may hold a session of its own: none, too,
    /// while the connection is left to its owner.
    pub fn readable_revision(&self, id: &str, provider: Provider) -> Result<Option<i64>> {
        Ok(self
            .connection_lease(id, provider)?
            .filter(|lease| lease.enabled && !lease.left_to_owner)
            .map(|lease| lease.revision))
    }
    pub fn connection_for(&self, id: &str, provider: Provider) -> Result<Connection> {
        let mut connection: Connection = self
            .collector(id, provider)?
            .one_as(
                "SELECT provider,enabled,status,error,updated_at,verified_at,account_label \
                 FROM connections WHERE provider=?",
                [provider.id()],
            )?
            .ok_or_else(|| Error::new("connection_required", 409))?;
        // Kept under the revision they were found at, so new credentials start without them.
        let kept = self.dsp(id)?.setting(&checks_key(provider), Value::Null)?;
        let revision = self.connection_revision(id, provider)?;
        if revision.is_some() && kept["revision"].as_i64() == revision {
            connection.checks = serde_json::from_value(kept["checks"].clone())?;
        }
        if provider.collector().allows_by_address() {
            connection.source_address = egress::source_address(&self.config);
        }
        Ok(connection)
    }
    /// Keeps what the DSP's connection to `provider` checked as it connected at `revision`,
    /// in the DSP's own settings: no more than how each check went, by its code.
    pub(crate) fn connection_checks(
        &self,
        id: &str,
        provider: Provider,
        revision: i64,
        checks: &[ConnectionCheck],
    ) -> Result<()> {
        self.dsp(id)?.set(
            &checks_key(provider),
            &json!({"revision":revision,"checks":checks}),
        )
    }
    /// Writes how far a sign-in to `provider` came, while `revision` is still the DSP's enabled
    /// connection's. One left to its owner goes on saying so until it's ready, whatever a check of
    /// theirs comes to, and never says that it's signing in: nothing else may go on with it
    /// meanwhile.
    pub fn connection_state(
        &self,
        id: &str,
        provider: Provider,
        revision: i64,
        status: &str,
        error: Option<&str>,
    ) -> Result<()> {
        let lease = self.connection_lease(id, provider)?;
        let left_to_owner = lease.is_some_and(|lease| lease.left_to_owner);
        let error = match status {
            "ready" => None,
            "signing_in" if left_to_owner => return Ok(()),
            _ if left_to_owner => Some(Code::CaptchaRequired.as_str()),
            _ => error,
        };
        self.collector(id, provider)?.exec(
            "UPDATE connections SET \
            status=?,error=?,updated_at=?,verified_at=CASE WHEN ?='ready' THEN ? ELSE \
            verified_at END WHERE provider=? AND revision=? AND \
            enabled=1",
            params![status, error, iso(), status, iso(), provider.id(), revision],
        )?;
        Ok(())
    }
    /// Has the DSP's connection to `provider` say that it's signing in, each of the `checks` its
    /// driver is about to ask, if it asks any, still waiting. Returns what it said until then.
    pub(crate) fn sign_in_begins(
        &self,
        id: &str,
        provider: Provider,
        revision: i64,
        checks: Option<&[ConnectionCheck]>,
    ) -> Result<Said> {
        let (status, error, updated_at) = self
            .collector(id, provider)?
            .one_as(
                "SELECT status,error,updated_at FROM connections WHERE provider=?",
                [provider.id()],
            )?
            .ok_or_else(|| Error::new("connection_required", 409))?;
        let said = Said {
            status,
            error,
            updated_at,
            checks: self.dsp(id)?.setting(&checks_key(provider), Value::Null)?,
        };
        self.connection_state(id, provider, revision, "signing_in", None)?;
        if let Some(checks) = checks {
            self.connection_checks(id, provider, revision, checks)?;
        }
        Ok(said)
    }
    /// Has a connection that still says it's signing in under `revision` say again what it `said`
    /// before: its sign-in was cut off, so nothing was learned of it.
    pub(crate) fn sign_in_cut_off(
        &self,
        id: &str,
        provider: Provider,
        revision: i64,
        said: &Said,
    ) -> Result<()> {
        let signing_in = self.collector(id, provider)?.exec(
            "UPDATE connections SET status=?,error=?,updated_at=? \
             WHERE provider=? AND revision=? AND status='signing_in'",
            params![
                said.status,
                said.error,
                said.updated_at,
                provider.id(),
                revision
            ],
        )?;
        let (dsp, key) = (self.dsp(id)?, checks_key(provider));
        if signing_in > 0 && dsp.setting(&key, Value::Null)? != said.checks {
            dsp.set(&key, &said.checks)?;
        }
        Ok(())
    }
    /// Ends a sign-in nobody finished under `revision`, where the connection still waits on it.
    pub(crate) fn expire_sign_in(&self, id: &str, provider: Provider, revision: i64) -> Result<()> {
        let waiting = self.collector(id, provider)?.one(
            "SELECT 1 FROM connections WHERE provider=? \
             AND status IN ('signing_in','needs_verification')",
            [provider.id()],
        )?;
        if waiting.is_none() {
            return Ok(());
        }
        let expired = Some("verification_expired");
        self.connection_state(id, provider, revision, "error", expired)
    }
    /// Marks a connection ready on fixture credentials, verified now, as a development
    /// seed's DSP shows it.
    pub fn connect_demo(&self, id: &str, provider: Provider, label: &str) -> Result<()> {
        self.collector(id, provider)?.exec(
            "UPDATE connections SET enabled=1,status='ready',account_label=?,verified_at=?",
            [label, &iso()],
        )?;
        Ok(())
    }
    /// Whether the DSP may connect to `provider` with these credentials here: valid as its
    /// collector reads them, and, when they need no browser, ones its collector will connect
    /// with. Asked before anything of the connection the DSP has is stopped or replaced, so
    /// credentials refused leave it as it was.
    pub fn accepts_credentials(&self, id: &str, provider: Provider, value: &Value) -> Result<()> {
        provider.validate_credentials(value)?;
        provider.collector().direct(self, id, value).map(drop)
    }
    pub fn save_credentials(&self, c: &Context, value: &Value, provider: Provider) -> Result<()> {
        self.revalidate(c, "connections.manage")?;
        let id = c.dsp.id.as_str();
        self.accepts_credentials(id, provider, value)?;
        let area = self.area(id, "secrets")?;
        let key = db::key_file(&area.join("vault.key"))?;
        db::write_private(
            &area.join(format!("{}.enc", provider.id())),
            crypto::encrypt(&key, &format!("{id}:{}:2", provider.id()), value)?.as_bytes(),
        )?;
        let connected = self.connection_revision(id, provider)?.is_some();
        self.collector(id, provider)?.exec("UPDATE connections SET \
            enabled=1,status='not_connected',error=NULL,account_label=?,verified_at=NULL,revision=revision+1,updated_at=? WHERE provider=?",
                [provider.collector().account_label(value),&iso(),provider.id()])?;
        if !connected {
            self.resume_provider_schedules(id, provider)?;
        }
        self.clear_collector_browser_state(id, provider)?;
        c.audit(self, "connection.credentials_saved", provider.id())
    }
    pub fn credentials(&self, id: &str, provider: Provider) -> Result<Value> {
        let area = self.area(id, "secrets")?;
        let path = area.join(format!("{}.enc", provider.id()));
        db::private_file(&path, false)?;
        let key = db::key_file(&area.join("vault.key"))?;
        crypto::decrypt(
            &key,
            &format!("{id}:{}:2", provider.id()),
            &std::fs::read_to_string(path)?,
        )
    }
    pub fn disable(&self, c: &Context, remove: bool, provider: Provider) -> Result<()> {
        self.revalidate(c, "connections.manage")?;
        let id = c.dsp.id.as_str();
        let connected = self.connection_revision(id, provider)?.is_some();
        let db = self.collector(id, provider)?;
        db.exec(
            "UPDATE connections SET \
            enabled=0,status='not_connected',error=NULL,revision=revision+1,updated_at=? \
            WHERE provider=?",
            [iso(), provider.id().into()],
        )?;
        // Disconnected already, it keeps what was paused then.
        if connected {
            self.pause_provider_schedules(id, provider)?;
        }
        self.clear_collector_browser_state(id, provider)?;
        if remove {
            let file = self
                .area(id, "secrets")?
                .join(format!("{}.enc", provider.id()));
            db::private_file(&file, false)?;
            if file.exists() {
                std::fs::remove_file(file)?;
            }
        }
        // Whether its saved login went with it is a fact of the event.
        let deleted = [("login", None, Some("deleted".to_owned()))];
        self.audit_with(
            Some(c.actor()),
            Some(id),
            "connection.disabled",
            provider.id(),
            None,
            if remove { &deleted } else { &[] },
        )
    }
    /// The lease of the DSP's account with `provider` a provider browser starts with, as
    /// `credential_lease`, while this backend serves the DSP: checked in the turn that takes it,
    /// so a start Disable and Delete finish around makes nothing in the deleted DSP's folder.
    pub fn browser_lease(&self, dsp: &str, provider: Provider) -> Result<File> {
        self.ensure_dsp_active(dsp)?;
        credential_lease(&self.config.root, dsp, provider)
    }
}

#[cfg(test)]
#[path = "../tests/backend/connections.rs"]
mod tests;
