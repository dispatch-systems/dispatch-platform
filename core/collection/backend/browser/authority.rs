//! Who a provider operation acts for, and whether they still may.
use super::Provider;
use crate::{Code, Result, State, accounts::Context, db::Store, ensure};
use std::sync::Arc;

/// The durable authority behind a provider operation. Member requests, jobs and live
/// readers have different revocation rules, but none may reach credentials, a browser
/// command or provider state through an unguarded/default path.
#[derive(Clone)]
pub(crate) enum ProviderAuthority {
    Member(Box<Context>),
    Job {
        id: String,
        owner: String,
    },
    /// A live reader's hook, while its feature, by its switch, is on for the DSP.
    Reader {
        reader: &'static str,
        feature: &'static str,
    },
}
impl ProviderAuthority {
    pub(super) fn check(&self, db: &Store, dsp: &str, provider: Provider) -> Result<()> {
        match self {
            Self::Member(context) => {
                let current = db.revalidate(context, "connections.manage")?;
                ensure(current.dsp.id == dsp, "permission_denied", 403)?;
                ensure(current.has(provider.id()), "not_found", 404)
            }
            Self::Job { id, owner } => {
                let current = db.guard(id, owner)?;
                ensure(current.id == dsp, "job_cancelled", 409)?;
                let job = db.job_row(id, Some(dsp))?;
                ensure(job.provider() == provider, "connection_changed", 409)?;
                unattended(db, dsp, provider)
            }
            Self::Reader { feature, .. } => {
                db.ensure_dsp_active(dsp)?;
                ensure(db.feature_enabled(dsp, feature)?, "feature_disabled", 409)?;
                unattended(db, dsp, provider)
            }
        }
    }
    /// The live reader it is, whose browser is its own alone: it never uses one another
    /// opened, and holds its own from the start, as a job does while it collects, so neither a
    /// job nor the sweep of idle browsers takes it.
    pub(super) fn reader(&self) -> Option<&'static str> {
        match self {
            Self::Reader { reader, .. } => Some(reader),
            _ => None,
        }
    }
    pub(crate) async fn revalidate(
        &self,
        state: &Arc<State>,
        dsp: &str,
        provider: Provider,
    ) -> Result<()> {
        let authority = self.clone();
        let dsp = dsp.to_owned();
        state
            .read(move |db| authority.check(db, &dsp, provider))
            .await
    }
}
/// Refuses what no person is there for while the connection is left to its owner, whose own
/// sign-in alone goes on (`Store::leave_to_owner`).
fn unattended(db: &Store, dsp: &str, provider: Provider) -> Result<()> {
    let left = db
        .connection_lease(dsp, provider)?
        .is_some_and(|lease| lease.left_to_owner);
    ensure(!left, Code::CaptchaRequired.as_str(), 409)
}
