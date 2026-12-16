//! Emails telling someone their own account's security changed: a new password, a second
//! factor added or removed, a recovery code used, the account locked, or a sign-in from a
//! browser it hasn't signed in from. A change they didn't make is one they hear of, with the
//! way back in. What they report has happened already, so one that can't be queued is noted
//! in the log and never undoes it.
use super::*;

/// A change to an account's security that its owner is told of.
pub(super) enum Change<'a> {
    PasswordChanged,
    PasswordReset,
    /// A passkey or authenticator app, as `factor` names it.
    FactorAdded {
        factor: &'a str,
    },
    FactorRemoved {
        factor: &'a str,
    },
    RecoveryCodeUsed,
    /// Locked after too many wrong second-factor codes, until the password is reset.
    Locked,
    /// Signed in from a browser this account hadn't signed in from, as `device` names it.
    NewBrowser {
        device: &'a str,
    },
}

impl Change<'_> {
    /// Its subject, heading and what happened, for `email`.
    fn words(&self, email: &str) -> (String, String, String) {
        let (subject, heading, said) = match self {
            Self::PasswordChanged => (
                "Your Dispatch password was changed".to_owned(),
                "Your password was changed".to_owned(),
                format!("The password for {email} was just changed."),
            ),
            Self::PasswordReset => (
                "Your Dispatch password was reset".to_owned(),
                "Your password was reset".to_owned(),
                format!("The password for {email} was just reset from an emailed link."),
            ),
            Self::FactorAdded { factor } => (
                format!("{} was added to your Dispatch account", article(factor)),
                format!("{} was added", article(factor)),
                format!("{} was just added to sign in to {email}.", article(factor)),
            ),
            Self::FactorRemoved { factor } => (
                format!("{} was removed from your Dispatch account", article(factor)),
                format!("{} was removed", article(factor)),
                format!("{} was just removed from {email}.", article(factor)),
            ),
            Self::RecoveryCodeUsed => (
                "A recovery code was used on your Dispatch account".to_owned(),
                "A recovery code was used".to_owned(),
                format!("A recovery code was just used to sign in to {email}."),
            ),
            Self::Locked => (
                "Your Dispatch account is locked".to_owned(),
                "Your account is locked".to_owned(),
                format!(
                    "After too many wrong sign-in codes, {email} was locked and signed out \
                     everywhere. Reset your password to sign in again."
                ),
            ),
            Self::NewBrowser { device } => (
                "New sign-in to your Dispatch account".to_owned(),
                "New sign-in".to_owned(),
                format!("{email} just signed in from {device}."),
            ),
        };
        (subject, heading, said)
    }
}

/// "A passkey", "An authenticator app".
fn article(factor: &str) -> String {
    let an = factor.starts_with(['a', 'e', 'i', 'o', 'u']);
    format!("{} {factor}", if an { "An" } else { "A" })
}

impl Store {
    /// Emails `user`, of `dsp`'s directory or the platform's, that `change` happened to their
    /// account, with a link to reset their password at `site`, where they sign in.
    pub(super) fn tell(&self, user: &PublicUser, dsp: Option<&str>, site: &Site, change: Change) {
        if !self.config.mail_available() {
            return;
        }
        let (subject, heading, said) = change.words(&user.email);
        let url = format!("{}/#forgot", self.config.site_origin(site));
        let mut paragraphs = vec![said.as_str()];
        if !matches!(change, Change::Locked) {
            paragraphs.push(
                "If this was you, you don't need to do anything. If it wasn't, reset your \
                 password now.",
            );
        }
        let mail = email::notice(&email::Notice {
            origin: &self.config.origin,
            dev: self.config.environment.is_preview(),
            subject: &subject,
            preheader: &said,
            heading: &heading,
            paragraphs: &paragraphs,
            action: Some(("Reset password", &url)),
            note: "",
            footer: "",
        });
        let context = MailContext::Security { user: &user.id };
        let queued = self
            .room_for_notice(&user.id, dsp)
            .and_then(|()| self.queue_mail(dsp, &user.email, &mail, context));
        if let Err(error) = queued {
            crate::foundation::observability::event(
                "warn",
                "account.notice_skipped",
                json!({"error":error.code}),
            );
        }
    }

    /// Refuses another notice while `user` has `NOTICES_PENDING` waiting to be sent, or `dsp`
    /// its share of every account's: one account changing its factors over and over, or one
    /// DSP's many, can't fill the queue every other account's notices wait in.
    fn room_for_notice(&self, user: &str, dsp: Option<&str>) -> Result<()> {
        let pending = "SELECT count(*) FROM outbox WHERE status='pending' AND kind='security'";
        ensure(
            self.platform
                .count(&format!("{pending} AND user_id=?"), [user])?
                < NOTICES_PENDING,
            "email_queue_full",
            429,
        )?;
        if let Some(dsp) = dsp {
            ensure(
                self.platform
                    .count(&format!("{pending} AND dsp_id=?"), [dsp])?
                    < self.config.security.mail_tenant_pending,
                "email_queue_full",
                429,
            )?;
        }
        Ok(())
    }
}

/// The most notices one account has waiting to be sent: those already waiting tell it to
/// look, so another adds nothing.
const NOTICES_PENDING: i64 = 5;

#[cfg(test)]
#[path = "../tests/backend/notices.rs"]
mod tests;
