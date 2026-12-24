//! Where a DSP's collecting stands, as the list of DSPs shows it.
use crate::{
    Result,
    collection::{
        api::types::{ConnectionStatus, ScheduleCollection},
        registry::Provider,
    },
    db::Store,
    manifest::registry,
};
use std::collections::BTreeMap;

#[derive(Default)]
pub(crate) struct CollectionSummary {
    /// Every connection's state, by provider.
    pub connections: BTreeMap<String, ConnectionStatus>,
    /// The latest collection any keeper knows of.
    pub last: Option<String>,
    /// The next scheduled collection, if a schedule is enabled.
    pub next: Option<String>,
}

impl Store {
    pub(crate) fn collection_summary(&self, id: &str) -> Result<CollectionSummary> {
        let mut summary = CollectionSummary::default();
        for provider in Provider::all() {
            let status: Option<(ConnectionStatus,)> = self.collector(id, provider)?.one_as(
                "SELECT status FROM connections WHERE provider=?",
                [provider.id()],
            )?;
            if let Some((status,)) = status {
                summary.connections.insert(provider.id().to_owned(), status);
            }
        }
        let owner = self.feature_owner(id)?;
        for keeper in registry()
            .features
            .iter()
            .filter(|feature| feature.belongs_to(owner.as_deref()))
            .flat_map(|feature| feature.keeps)
        {
            let collected = keeper.last_collected(self, id)?;
            summary.last = summary.last.take().max(collected);
        }
        let next: Option<(Option<String>,)> = self.dsp(id)?.one_as(
            "SELECT MIN(next_run) FROM collection_schedules WHERE enabled=1 \
            AND collection IN (SELECT value FROM json_each(?))",
            [ScheduleCollection::known()?],
        )?;
        summary.next = next.and_then(|(at,)| at);
        Ok(summary)
    }
}
