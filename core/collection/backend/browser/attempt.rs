use crate::{Error, Result, db, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    failures: u8,
    blocked_until: i64,
    pending: bool,
    manual: bool,
    recover: bool,
}
pub struct Attempts {
    path: PathBuf,
    record: Record,
}
/// Refuses to start a browser for a provider that is cooling down.
pub(super) fn preflight(profile: &Path, provider: &str, retry: bool) -> Result<()> {
    Attempts::beside(profile, provider)?.check(retry)?;
    Ok(())
}
impl Attempts {
    /// A provider's attempt record lives beside its browser profile.
    pub fn beside(profile: &Path, provider: &str) -> Result<Self> {
        Self::open(
            &profile
                .parent()
                .ok_or_else(|| Error::new("unsafe_storage_path", 500))?
                .join(format!("{provider}-attempt.json")),
        )
    }
    pub fn open(path: &Path) -> Result<Self> {
        db::private_file(path, false)?;
        let mut record: Record = if path.exists() {
            ensure(
                std::fs::metadata(path)?.len() <= 4096,
                "attempt_state_invalid",
                409,
            )?;
            serde_json::from_slice(&std::fs::read(path)?)
                .map_err(|_| Error::new("attempt_state_invalid", 409))?
        } else {
            Record::default()
        };
        ensure(
            record.failures <= 3 && record.blocked_until >= 0,
            "attempt_state_invalid",
            409,
        )?;
        if record.pending {
            record.pending = false;
            record.manual = true;
            record.recover = true;
        }
        let this = Self {
            path: path.into(),
            record,
        };
        this.persist()?;
        Ok(this)
    }
    fn persist(&self) -> Result<()> {
        db::write_private(&self.path, &serde_json::to_vec(&self.record)?)
    }
    /// Interrupted submissions may only observe an existing authenticated session.
    pub fn check(&self, retry: bool) -> Result<bool> {
        ensure(
            self.record.blocked_until <= crate::db::now(),
            "attempt_cooldown",
            409,
        )?;
        if self.record.manual && self.record.recover {
            return Ok(true);
        }
        ensure(
            !self.record.pending && (!self.record.manual || retry && self.record.failures < 3),
            "manual_verification_required",
            409,
        )?;
        Ok(false)
    }
    pub fn submitted(&mut self) -> Result<()> {
        self.record.pending = true;
        self.record.manual = false;
        self.record.recover = false;
        self.persist()
    }
    pub fn succeeded(&mut self) -> Result<()> {
        self.record = Record::default();
        self.persist()
    }
    /// The provider asks for a person: only the owner's own sign-in starts from here on.
    /// Credentials it refused before stay counted.
    pub(super) fn leave_to_owner(&mut self) -> Result<()> {
        self.record.pending = false;
        self.record.manual = true;
        self.record.recover = false;
        self.persist()
    }
    pub fn failed(&mut self, code: &str) -> Result<()> {
        if !self.record.pending {
            return Ok(());
        }
        self.record.pending = false;
        if crate::Code::text_is_any(code, crate::Code::REJECTED_CREDENTIALS) {
            self.record.failures = (self.record.failures + 1).min(3);
            self.record.manual = self.record.failures == 3;
            self.record.blocked_until = crate::db::now()
                + match self.record.failures {
                    1 => 300_000,
                    2 => 1_800_000,
                    _ => 0,
                };
            self.record.recover = false;
        } else {
            self.record.manual = true;
            self.record.recover = !crate::Code::text_is_any(code, crate::Code::NEEDS_OWNER);
        }
        self.persist()
    }
}

#[cfg(test)]
#[path = "../../tests/backend/browser/attempt.rs"]
mod tests;
