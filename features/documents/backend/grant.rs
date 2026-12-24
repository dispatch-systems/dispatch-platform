//! An operation's captured local replacement-grant identity. This is not OAuth material or
//! authority: every admission and publication still checks the current DSP and connection.
use super::{
    mirror::{self, Mirror},
    storage::{Connection, DocumentsStore},
};
use dispatch_core::{Changes, Error, Result, State, db::Store, ensure};
use std::{path::PathBuf, sync::Arc};

#[derive(Clone)]
pub(super) struct Admission {
    state: Arc<State>,
    owner: Grant,
}
impl Admission {
    pub fn new(state: &Arc<State>, owner: &Grant) -> Self {
        Self {
            state: Arc::clone(state),
            owner: owner.clone(),
        }
    }
    pub async fn check(&self) -> Result<()> {
        self.owner.admit(&self.state).await
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) struct Key {
    pub namespace: PathBuf,
    pub dsp: String,
    pub generation: String,
}
#[derive(Clone)]
pub(super) struct Grant {
    pub key: Key,
    pub connection: Connection,
    pub mirror: Arc<Mirror>,
    member: Option<(
        dispatch_core::accounts::Context,
        dispatch_core::server::http::route::Dsp,
    )>,
}
impl Grant {
    /// Called only inside a State read/write turn; no lazy storage writes in a shared read.
    pub fn capture(db: &Store, dsp: &str, expected: Option<&str>) -> Result<Self> {
        db.ensure_dsp_active(dsp)?;
        ensure(
            db.feature_enabled(dsp, "documents")?,
            "feature_disabled",
            403,
        )?;
        let connection = db
            .documents_connection(dsp)?
            .ok_or_else(|| Error::new("documents_not_connected", 409))?;
        ensure(!connection.broken, "google_connection_broken", 409)?;
        ensure(
            expected.is_none_or(|value| value == connection.generation),
            "documents_not_connected",
            409,
        )?;
        ensure(
            !connection.generation.is_empty(),
            "documents_not_connected",
            409,
        )?;
        let key = Key {
            namespace: db.config.environment_root(),
            dsp: dsp.into(),
            generation: connection.generation.clone(),
        };
        let mirror = mirror::of(&key);
        Ok(Self {
            key,
            connection,
            mirror,
            member: None,
        })
    }
    /// Refuses a grant no longer the DSP's, or one whose member may no longer use it. For a
    /// grant captured for a member, answers their access as this turn finds it.
    pub fn check(&self, db: &Store) -> Result<Option<dispatch_core::accounts::Context>> {
        let member = match &self.member {
            Some((c, access)) => Some(access.revalidate(db, c)?),
            None => None,
        };
        ensure(
            db.config.environment_root() == self.key.namespace,
            "documents_not_connected",
            409,
        )?;
        db.ensure_dsp_active(&self.key.dsp)?;
        ensure(
            db.feature_enabled(&self.key.dsp, "documents")?,
            "feature_disabled",
            403,
        )?;
        let current = db
            .documents_connection(&self.key.dsp)?
            .ok_or_else(|| Error::new("documents_not_connected", 409))?;
        ensure(!current.broken, "google_connection_broken", 409)?;
        ensure(
            current == self.connection && mirror::current(&self.key, &self.mirror),
            "documents_not_connected",
            409,
        )?;
        Ok(member)
    }
    /// Already completed sharing bookkeeping is kept through suspension, but never under a
    /// replacement/deleted/broken generation. No provider work is admitted here.
    pub async fn run_finished<T: Send + 'static>(
        &self,
        state: &Arc<State>,
        f: impl FnOnce(&Store, &Grant) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let owner = self.clone();
        state
            .write(Changes::Everything, move |db| {
                ensure(
                    db.config.environment_root() == owner.key.namespace
                        && db.documents_connection(&owner.key.dsp)?.as_ref()
                            == Some(&owner.connection)
                        && mirror::current(&owner.key, &owner.mirror),
                    "documents_not_connected",
                    409,
                )?;
                f(db, &owner)
            })
            .await
    }
    /// A short shared transition protects publication from reconnect/disconnect/deletion.
    /// Never await provider work, refresh turns, or renewal turns inside this closure.
    pub async fn read<T: Send + 'static>(
        &self,
        state: &Arc<State>,
        f: impl FnOnce(&Store, &Grant) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let owner = self.clone();
        state
            .read(move |db| {
                owner.check(db)?;
                f(db, &owner)
            })
            .await
    }
    /// The check alone, in a shared transition of its own: before a provider attempt, and
    /// before an answer nothing else was read for.
    pub async fn admit(&self, state: &Arc<State>) -> Result<()> {
        self.read(state, |_, _| Ok(())).await
    }
    /// Actual provenance, sharing and audit changes retain the exclusive State transition.
    pub async fn run<T: Send + 'static>(
        &self,
        state: &Arc<State>,
        f: impl FnOnce(&Store, &Grant) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let owner = self.clone();
        state
            .write(Changes::Everything, move |db| {
                owner.check(db)?;
                f(db, &owner)
            })
            .await
    }
    /// As `run`, for what a member changes: `f` records it with their access as the check
    /// in this transition found it. A grant captured for no member has none to change as.
    pub async fn run_member<T: Send + 'static>(
        &self,
        state: &Arc<State>,
        f: impl FnOnce(&Store, dispatch_core::accounts::Context) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let owner = self.clone();
        state
            .write(Changes::Everything, move |db| {
                let member = owner
                    .check(db)?
                    .ok_or_else(|| Error::new("permission_denied", 403))?;
                f(db, member)
            })
            .await
    }
}
pub(super) async fn capture_member(
    state: &Arc<State>,
    c: dispatch_core::accounts::Context,
    access: dispatch_core::server::http::route::Dsp,
    expected: Option<String>,
) -> Result<Grant> {
    state
        .read(move |db| {
            let c = access.revalidate(db, &c)?;
            let mut owner = Grant::capture(db, &c.dsp.id, expected.as_deref())?;
            owner.member = Some((c, access));
            Ok(owner)
        })
        .await
}
pub(super) async fn capture(
    state: &Arc<State>,
    dsp: &str,
    expected: Option<String>,
) -> Result<Grant> {
    let dsp = dsp.to_owned();
    state
        .read(move |db| Grant::capture(db, &dsp, expected.as_deref()))
        .await
}
