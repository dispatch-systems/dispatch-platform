//! Automations's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use super::types::AutomationsSummary;
use crate::AutomationsStore;
use dispatch_core::{
    Result,
    db::Store,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Member, Route, read},
    },
};

const VIEW: Dsp = Dsp("automations.view");

pub fn routes() -> Vec<Route> {
    vec![read("/api/dsp/automations", VIEW, summary)]
}

fn summary(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&AutomationsSummary {
        dsp_id: c.dsp_id().to_owned(),
        items: db.automations_items(c.dsp_id())?.len(),
    })
}
