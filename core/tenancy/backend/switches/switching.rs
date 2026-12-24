//! Switching a feature for a DSP, with all that follows from it.
use super::SwitchedFeatures;
use crate::{
    Changes, Result, State,
    collection::registry::Provider,
    db::Store,
    manifest::{
        events::{self, PeopleChanged},
        registry,
    },
    tenancy::catalog,
};
use std::sync::{Arc, atomic::Ordering};

/// The switch someone asks for.
pub struct Asked {
    pub feature: String,
    pub enabled: bool,
    pub actor: String,
    /// Asked by an agent's session on Dev: refused when it would switch on a feature that reads
    /// a provider live, as those reads go on until someone switches it off, on an account Dev
    /// may share with Production.
    pub agent: bool,
}

/// Switches a feature for the DSP `dsp`, as `asked` lets in the turn that writes it. Switching
/// one off stops what it ran for the DSP: its jobs and live collection in the database, then its
/// browsers outside it. Switching a page that runs collections back on retimes its schedules
/// from now and wakes the scheduler, and a feature whose data names people, switched on, has
/// them told apart at once rather than at its next collection.
pub async fn switch<F>(state: &Arc<State>, dsp: &str, asked: F) -> Result<SwitchedFeatures>
where
    F: FnOnce(&Store) -> Result<Asked> + Send + 'static,
{
    let at = dsp.to_owned();
    let (switched, cancelled) = state
        .write(Changes::Everything, move |db| {
            let Asked {
                feature,
                enabled,
                actor,
                agent,
            } = asked(db)?;
            let switched = db.switch_feature(&at, &feature, enabled, &actor, agent)?;
            let cancelled = stop_collections(db, &at, &switched)?;
            retime_schedules(db, &at, &switched)?;
            Ok((switched, cancelled))
        })
        .await?;
    for (provider, revision) in cancelled {
        state
            .browsers
            .revoke_provider_revision(dsp, revision, provider)
            .await;
    }
    for provider in stopped(&switched) {
        state.browsers.revoke_for(dsp, provider).await;
    }
    if names_people(&switched) {
        events::publish(state, dsp, PeopleChanged).await;
    }
    state.schedule_revision.fetch_add(1, Ordering::Release);
    Ok(switched)
}

/// Cancels the jobs of each page switched off, only its own, and all of each connection's
/// switched off. Answers with the connection revisions whose browsers were running the pages'.
fn stop_collections(
    db: &Store,
    dsp: &str,
    switched: &SwitchedFeatures,
) -> Result<Vec<(Provider, i64)>> {
    let mut cancelled = Vec::new();
    for provider in Provider::all() {
        for kind in provider.job_kinds() {
            if catalog::automation(kind).is_some_and(|page| switched_off(switched, page)) {
                let revisions = db.cancel_kind(dsp, provider, kind)?;
                cancelled.extend(revisions.into_iter().map(|revision| (provider, revision)));
            }
        }
    }
    for provider in stopped(switched) {
        db.cancel_provider(dsp, provider)?;
    }
    Ok(cancelled)
}

fn retime_schedules(db: &Store, dsp: &str, switched: &SwitchedFeatures) -> Result<()> {
    for (feature, on) in &switched.changed {
        if *on && catalog::automates(&[feature.id.to_owned()]) {
            let row = db.find_dsp(dsp)?;
            db.retime_feature_schedules(dsp, &row.timezone, feature.id)?;
        }
    }
    Ok(())
}

fn switched_off(switched: &SwitchedFeatures, id: &str) -> bool {
    switched.changed.iter().any(|(f, on)| f.id == id && !on)
}

/// Connections switched off by this change, including dependency cascades.
fn stopped(switched: &SwitchedFeatures) -> impl Iterator<Item = Provider> {
    Provider::all().filter(|provider| switched_off(switched, provider.id()))
}

/// Whether a feature whose data names people came on.
fn names_people(switched: &SwitchedFeatures) -> bool {
    registry()
        .features
        .iter()
        .filter(|feature| !feature.people.is_empty())
        .any(|feature| {
            switched
                .changed
                .iter()
                .any(|(f, on)| *on && f.id == feature.switch.id)
        })
}
