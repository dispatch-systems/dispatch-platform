//! Provider connections. Signing in drives a real browser, so these handlers
//! wait outside the database and check the member's permission again after
//! every wait, before anything is written or answered.
use crate::{
    Changes, Error, Result, State,
    accounts::Context,
    collection::{
        api::types::Connection,
        browser::{Provider, ProviderAuthority},
    },
    db::Store,
    ensure,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, optional},
        route::{Dsp, Grant, Member, Route, async_get, async_post, read},
    },
};
use serde_json::{Value, json};
use std::sync::Arc;

const MANAGE: Dsp = Dsp("connections.manage");
// Failures a member can recover from in the same browser session.
pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/connections", MANAGE, connection),
        async_get(
            "/api/dsp/connections/{provider}",
            MANAGE,
            provider_connection,
        ),
        async_post("/api/dsp/connections/{provider}", MANAGE, save),
        async_post("/api/dsp/connections/{provider}/check", MANAGE, check),
        async_post("/api/dsp/connections/{provider}/disable", MANAGE, disable),
        async_post("/api/dsp/connections/{provider}/verify", MANAGE, verify),
        async_get(
            "/api/dsp/connections/{provider}/screenshot",
            MANAGE,
            screenshot,
        ),
        async_post("/api/dsp/connections/{provider}/assist", MANAGE, assist),
        async_post("/api/dsp/connections/{provider}/submit", MANAGE, submit),
    ]
}

/// A provider's connection, with the browser session a member can take over when there
/// is one.
pub fn summary(db: &Store, c: &Member, provider: Provider) -> Result<Connection> {
    let mut value = db.connection_for(c.dsp_id(), provider)?;
    if let Some(session) = c.state.browsers.get_for(c.dsp_id(), provider)
        && session.interactive()
    {
        value.verification_session_id = Some(session.id.clone());
    }
    Ok(value)
}

// The original provider's connection has an address of its own, from before every
// provider had one.
fn connection(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    let original = Provider::original().ok_or_else(|| Error::new("not_found", 404))?;
    ensure(c.has(original.id()), "not_found", 404)?;
    Reply::of(&summary(db, c, original)?)
}

// Every flow starts the same way: who is asking, and about which provider. An
// unknown provider answers `not_found`, but only to someone allowed to ask.
async fn open(state: &Arc<State>, input: &Input, access: Dsp) -> Result<(Context, Provider)> {
    let auth = input.clone();
    let c = state.read(move |db| access.authorize(db, &auth)).await?;
    let provider = Provider::parse(input.param("provider"))?;
    // A connection the DSP does not have is as unknown as one that never existed.
    ensure(c.has(provider.id()), "not_found", 404)?;
    Ok((c, provider))
}

async fn revalidate(state: &Arc<State>, c: &Context, access: Dsp) -> Result<()> {
    let context = c.clone();
    state
        .read(move |db| access.revalidate(db, &context).map(|_| ()))
        .await
}

// Every flow ends the same way too: the connection as it now stands, for a
// member who may still see it.
async fn answer(state: &Arc<State>, c: &Context, provider: Provider) -> Result<Reply> {
    let connection = state.connection(c, provider).await?;
    Reply::of(&connection)
}

// Cancels the provider's jobs, then closes its browser, before credentials change.
async fn stop(state: &Arc<State>, c: &Context, provider: Provider, access: Dsp) -> Result<()> {
    let context = c.clone();
    state
        .write(Changes::Everything, move |db| {
            access.revalidate(db, &context)?;
            db.cancel_provider(context.dsp.id.as_str(), provider)
        })
        .await?;
    state.browsers.revoke_for(c.dsp.id.as_str(), provider).await;
    Ok(())
}

async fn provider_connection(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (c, provider) = open(&state, &input, access).await?;
    let connection = state.connection(&c, provider).await?;
    Reply::of(&connection)
}

async fn save(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (c, provider) = open(&state, &input, access).await?;
    let id = c.dsp.id.as_str();
    let _operation = state.browsers.operation(id)?;
    let (context, credentials) = (c.clone(), input.body);
    // Refused before its jobs are cancelled and its browser closed, as before it's replaced,
    // and asked only for a member who still manages the DSP's connections.
    let credentials = state
        .read(move |db| {
            access.revalidate(db, &context)?;
            db.accepts_credentials(context.dsp.id.as_str(), provider, &credentials)?;
            Ok(credentials)
        })
        .await?;
    stop(&state, &c, provider, access).await?;
    let context = c.clone();
    state
        .write(Changes::Everything, move |db| {
            db.save_credentials(&context, &credentials, provider)
        })
        .await?;
    state
        .ensure_provider_browser(
            id,
            true,
            provider,
            ProviderAuthority::Member(Box::new(c.clone())),
        )
        .await?;
    answer(&state, &c, provider).await
}

async fn check(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (c, provider) = open(&state, &input, access).await?;
    let id = c.dsp.id.as_str();
    let _operation = state.browsers.operation(id)?;
    v::fields(&input.body, &[])?;
    state
        .ensure_provider_browser(
            id,
            true,
            provider,
            ProviderAuthority::Member(Box::new(c.clone())),
        )
        .await?;
    answer(&state, &c, provider).await
}

async fn disable(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    let (c, provider) = open(&state, &input, access).await?;
    let _operation = state.browsers.operation(c.dsp.id.as_str())?;
    v::fields(&input.body, &["removeCredentials"])?;
    let remove = optional(&input.body, "removeCredentials", v::boolean)?.unwrap_or(false);
    stop(&state, &c, provider, access).await?;
    let context = c.clone();
    state
        .write(Changes::Everything, move |db| {
            db.disable(&context, remove, provider)
        })
        .await?;
    answer(&state, &c, provider).await
}

// What a member does inside a browser session that is waiting for them.
#[derive(Clone, Copy, PartialEq)]
enum Step {
    Verify,
    Screenshot,
    Assist,
    Submit,
}

async fn verify(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    step(state, input, access, Step::Verify).await
}
async fn screenshot(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    step(state, input, access, Step::Screenshot).await
}
async fn assist(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    step(state, input, access, Step::Assist).await
}
async fn submit(state: Arc<State>, input: Input, access: Dsp) -> Result<Reply> {
    step(state, input, access, Step::Submit).await
}

async fn step(state: Arc<State>, input: Input, access: Dsp, step: Step) -> Result<Reply> {
    let (c, provider) = open(&state, &input, access).await?;
    let b = &input.body;
    let expired = || Error::new("verification_expired", 409);
    let session = state
        .browsers
        .get_for(c.dsp.id.as_str(), provider)
        .ok_or_else(expired)?;
    if step != Step::Verify {
        let sent = if step == Step::Screenshot {
            &input.query
        } else {
            b
        };
        let allowed: &[&str] = if step == Step::Assist {
            &["sessionId", "input"]
        } else {
            &["sessionId"]
        };
        v::fields(sent, allowed)?;
        let current = v::text(sent, "sessionId", 36, 36)? == session.id;
        ensure(current, "verification_expired", 409)?;
    }
    let (command, types, timeout) = match step {
        Step::Verify => {
            v::fields(b, &["code"])?;
            (
                json!({"action":"verify","code":v::text(b, "code", 1, 128)?}),
                vec!["ready", "challenge"],
                180,
            )
        }
        Step::Screenshot => {
            ensure(session.interactive(), "verification_expired", 409)?;
            (json!({"action":"screenshot"}), vec!["screenshot"], 10)
        }
        Step::Assist => {
            ensure(session.interactive(), "verification_expired", 409)?;
            validate_browser_input(&b["input"])?;
            (
                json!({"action":"assist","input":b["input"]}),
                vec!["assisted"],
                15,
            )
        }
        Step::Submit => {
            if session.ready() {
                return answer(&state, &c, provider).await;
            }
            (
                json!({"action":"complete_assistance"}),
                vec!["ready", "challenge"],
                180,
            )
        }
    };
    let authority = ProviderAuthority::Member(Box::new(c.clone()));
    let result = session
        .request_guarded(command, &types, timeout, &state, &authority)
        .await;
    if [Step::Verify, Step::Submit].contains(&step)
        && let Err(error) = state.browser_result(&session, &result, &authority).await
    {
        if authority
            .revalidate(&state, &session.dsp, session.provider)
            .await
            .is_ok()
        {
            state.browsers.revoke_current(&session).await;
        }
        return Err(error);
    }
    let value = match result {
        Ok(value) => value,
        Err(error) => {
            if !error.is_any(crate::Code::RECOVERABLE)
                && authority
                    .revalidate(&state, &session.dsp, session.provider)
                    .await
                    .is_ok()
            {
                state.browsers.revoke_current(&session).await;
            }
            return Err(error);
        }
    };
    revalidate(&state, &c, access).await?;
    if step == Step::Screenshot {
        let shot = json!({"image":value["image"],"sessionId":session.id});
        return Ok(Reply::json(shot));
    }
    if step == Step::Assist {
        return Ok(Reply::ok());
    }
    ensure(
        step != Step::Submit || session.ready(),
        "verification_incomplete",
        409,
    )?;
    let context = c.clone();
    state
        .write(Changes::Everything, move |db| {
            access.revalidate(db, &context)?;
            context.audit(db, "connection.verification_submitted", provider.id())
        })
        .await?;
    answer(&state, &c, provider).await
}

fn validate_browser_input(input: &Value) -> Result<()> {
    let kind = v::choice(
        input,
        "kind",
        &["click", "pointer", "scroll", "type", "key"],
    )?;
    match kind {
        "type" => {
            v::fields(input, &["kind", "text"])?;
            v::text(input, "text", 1, 256)?;
        }
        "key" => {
            v::fields(input, &["kind", "key", "shift"])?;
            v::choice(
                input,
                "key",
                &[
                    "Enter",
                    "Tab",
                    "Backspace",
                    "Delete",
                    "Escape",
                    "ArrowDown",
                    "ArrowUp",
                    "ArrowLeft",
                    "ArrowRight",
                    "Home",
                    "End",
                    "PageUp",
                    "PageDown",
                ],
            )?;
            if input.get("shift").is_some() {
                v::boolean(input, "shift")?;
            }
        }
        _ => {
            v::fields(
                input,
                match kind {
                    "pointer" => &["kind", "phase", "x", "y", "pressed"],
                    "scroll" => &["kind", "x", "y", "deltaX", "deltaY"],
                    _ => &["kind", "x", "y"],
                },
            )?;
            for (key, min, max) in [("x", 0., 1600.), ("y", 0., 1100.)] {
                ensure(
                    input[key]
                        .as_f64()
                        .is_some_and(|n| (min..=max).contains(&n)),
                    "invalid_input",
                    400,
                )?;
            }
            if kind == "pointer" {
                v::choice(input, "phase", &["down", "move", "up"])?;
                v::boolean(input, "pressed")?;
            }
            if kind == "scroll" {
                for key in ["deltaX", "deltaY"] {
                    ensure(
                        input[key]
                            .as_f64()
                            .is_some_and(|n| (-2000.0..=2000.0).contains(&n)),
                        "invalid_input",
                        400,
                    )?;
                }
            }
        }
    }
    Ok(())
}
