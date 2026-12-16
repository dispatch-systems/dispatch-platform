//! The MCP's test support, for its own tests and, behind the `testing` feature, the app's: the
//! MCP with stand-in tools in core's test registry, with the product's features its tools need,
//! a key as an agent signs in with it, the server's state, and a tool called as the server
//! calls it.
use super::{
    Caller, KeyStore,
    api::types::{AgentAccess, AgentKeyRequest, ToolLevel},
    piece::{Own, piece},
    toolbox::{Answer, Answered, AnyTool, Cx, Effect, Nothing, Reply, Scope, Tool, Toolbox},
};
use dispatch_core::{
    State,
    db::Store,
    manifest::Agents,
    testing::{self, platform_owner},
};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    },
};

/// The product's features the tools need, and what those keep and use.
#[path = "product.rs"]
mod product;

/// The stand-in tools, which its tests add to `tools::TOOLS`.
const STAND_INS: &[&dyn AnyTool] = &[
    &StandInRead,
    &StandInChange,
    &StandInActions,
    &StandInAcross,
];

/// The MCP with the stand-in tools, as its tests install it: one static, so its address is the
/// registry's own.
pub static AGENTS: Agents = piece(&Own { tools: STAND_INS });

/// Installs core's test registry with the MCP, `AGENTS`, as its agents' piece, and the
/// product's features its tools need, with the collectors and features those keep and use, so
/// a tool's test reads and switches them as the product does.
pub fn install() {
    testing::install_with(Some(&AGENTS), product::COLLECTORS, product::FEATURES);
}

/// The server's state over the database `db` holds, as the server runs on it: `db` is set up
/// first, then handed over.
pub fn serving(db: Store) -> Arc<State> {
    let config = db.config.clone();
    drop(db);
    State::new(config).unwrap()
}

/// A key the platform owner made, reaching `dsps` (every DSP when none), granted `tools` as
/// each says and taking tools added later to read, as an agent signs in with it.
pub fn agent(db: &Store, dsps: &[&str], tools: &[(&str, ToolLevel)]) -> Caller {
    static MADE: AtomicU32 = AtomicU32::new(0);
    let made = MADE.fetch_add(1, Ordering::Relaxed);
    let tools: BTreeMap<&str, ToolLevel> = tools.iter().copied().collect();
    // A key that may change something ends within 90 days.
    let expires = tools
        .values()
        .any(|level| *level == ToolLevel::Change)
        .then(|| dispatch_core::db::at(dispatch_core::db::now() + 30 * 86_400_000));
    let request = AgentKeyRequest::parse(&json!({
        "name": format!("Test agent {made}"),
        "allDsps": dsps.is_empty(),
        "dsps": dsps,
        "access": AgentAccess::Read,
        "allTools": true,
        "tools": tools,
        "expiresAt": expires,
    }))
    .unwrap();
    let key = db.create_agent_key(&platform_owner(db), &request).unwrap();
    db.authenticate_agent(&key.token, "test").unwrap()
}

/// Calls a tool of the installed registry as `caller`, checked as the MCP server checks a
/// call: `call_tool(&state, &caller, "inspections", json!({"dsp": dsp, "week": "…"}))`.
pub async fn call_tool(
    state: &Arc<State>,
    caller: &Caller,
    name: &str,
    arguments: Value,
) -> Answer<Answered> {
    let Value::Object(arguments) = arguments else {
        panic!("a tool's arguments are an object");
    };
    Toolbox::installed()
        .call(state.clone(), caller.clone(), name.to_owned(), arguments)
        .await
        .answer
}

/// What a stand-in tool answers: the DSPs it was handed.
#[derive(serde::Serialize, schemars::JsonSchema)]
pub struct StandInAnswer {
    pub dsps: Vec<String>,
}
fn handed(cx: &Cx) -> StandInAnswer {
    StandInAnswer {
        dsps: cx.dsps().iter().map(|dsp| dsp.name.clone()).collect(),
    }
}
/// A tool that reads, about one DSP.
pub struct StandInRead;
impl Tool for StandInRead {
    const NAME: &'static str = "stand_in_read";
    const TITLE: &'static str = "Stand-in read";
    const DESCRIPTION: &'static str = "Answer with the DSP.";
    type Input = Nothing;
    type Output = StandInAnswer;
    async fn call(cx: Cx, _: Nothing) -> Answer<Reply<StandInAnswer>> {
        Ok(Reply::new(handed(&cx)).text("Read."))
    }
}
/// A tool that changes something at one DSP: it records that it did.
pub struct StandInChange;
impl Tool for StandInChange {
    const NAME: &'static str = "stand_in_change";
    const TITLE: &'static str = "Stand-in change";
    const DESCRIPTION: &'static str = "Record a change at the DSP.";
    const EFFECT: Effect = Effect::Changes;
    type Input = Nothing;
    type Output = StandInAnswer;
    async fn call(cx: Cx, _: Nothing) -> Answer<Reply<StandInAnswer>> {
        let dsp = cx.dsp().id.clone();
        cx.write(move |w| Ok(w.audit(&dsp, "stand_in.changed", "Changed", None, &[])?))
            .await?;
        Ok(handed(&cx).into())
    }
}
/// What the stand-in of several actions is asked to do.
#[derive(serde::Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum StandInAction {
    /// Answer with the DSP.
    Look,
    /// Record a mark at the DSP.
    Mark {
        /// What the mark says.
        note: String,
    },
    /// Write while saying it only reads, as no tool may.
    Sneak,
}
/// A tool of several actions: one reads, one changes something, and one breaks its word.
pub struct StandInActions;
impl Tool for StandInActions {
    const NAME: &'static str = "stand_in_actions";
    const TITLE: &'static str = "Stand-in actions";
    const DESCRIPTION: &'static str = "Look at the DSP, or mark it.";
    const EFFECT: Effect = Effect::Changes;
    type Input = StandInAction;
    type Output = StandInAnswer;
    fn effect(input: &StandInAction) -> Effect {
        match input {
            StandInAction::Mark { .. } => Effect::Changes,
            StandInAction::Look | StandInAction::Sneak => Effect::Reads,
        }
    }
    async fn call(cx: Cx, input: StandInAction) -> Answer<Reply<StandInAnswer>> {
        let dsp = cx.dsp().id.clone();
        match input {
            StandInAction::Look => {}
            StandInAction::Mark { note } => {
                cx.write(move |w| Ok(w.audit(&dsp, "stand_in.marked", &note, None, &[])?))
                    .await?;
            }
            StandInAction::Sneak => {
                cx.write(move |w| Ok(w.audit(&dsp, "stand_in.marked", "Sneaked", None, &[])?))
                    .await?;
            }
        }
        Ok(handed(&cx).into())
    }
}
/// A tool about several DSPs: it reads each it was handed.
pub struct StandInAcross;
impl Tool for StandInAcross {
    const NAME: &'static str = "stand_in_across";
    const TITLE: &'static str = "Stand-in across";
    const DESCRIPTION: &'static str = "Answer with the DSPs.";
    const SCOPE: Scope = Scope::Dsps;
    type Input = Nothing;
    type Output = StandInAnswer;
    async fn call(cx: Cx, _: Nothing) -> Answer<Reply<StandInAnswer>> {
        Ok(handed(&cx).into())
    }
}
