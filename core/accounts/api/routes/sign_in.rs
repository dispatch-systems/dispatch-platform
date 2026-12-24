//! Signing in and out, and changing or recovering a password.
use crate::{
    Changes, Result, State,
    accounts::{
        SessionLifetime, SignIn,
        api::requests::{LoginRequest, PasswordRequest, ResetRequest},
    },
    db::Store,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, known_browser_cookie},
        route::{Grant, Public, Route, Session, User, async_post, write},
    },
};
use std::sync::Arc;

pub fn routes() -> Vec<Route> {
    vec![
        async_post("/api/auth/login", Public, login),
        async_post(crate::accounts::browser::EXCHANGE, Public, observation),
        write("/api/auth/logout", Session, logout).bookkeeping(),
        async_post("/api/auth/password", Session, change_password),
        async_post("/api/auth/forgot-password", Public, forgot_password),
        async_post("/api/auth/reset-password", Public, reset_password),
    ]
}

async fn observation(state: Arc<State>, input: Input, _: Public) -> Result<Reply> {
    v::fields(&input.body, &["token"])?;
    // Credentials are accepted only in the JSON body, never query strings or links.
    v::fields(&input.query, &[])?;
    let raw = v::text(&input.body, "token", 1, 2048)?.to_owned();
    state
        .read(move |db| crate::accounts::browser::exchange(db, &input, &raw))
        .await
}

async fn login(state: Arc<State>, input: Input, _: Public) -> Result<Reply> {
    let login = LoginRequest::parse(&input.body)?;
    let lifetime = if login.remember_me {
        SessionLifetime::Remembered
    } else {
        SessionLifetime::Standard
    };
    let development = state.config.development;
    let sign_in = SignIn {
        email: login.email,
        password: login.password,
        user_agent: input.header("user-agent").to_owned(),
        browser: input.known_browser(development).to_owned(),
        ip: input.ip,
    };
    let signed = state.login(sign_in, lifetime, input.site).await?;
    Ok(Reply::signed_in(&signed.session, development, lifetime)
        .cookie(known_browser_cookie(&signed.browser, development)))
}

fn logout(db: &Store, user: &User, _: &Input) -> Result<Reply> {
    db.people(user)?
        .exec("DELETE FROM sessions WHERE hash=?", [&user.hash])?;
    Ok(Reply::signed_out(&user.state.config))
}

// Hashing a password waits outside the database, so the session is read first.
async fn change_password(state: Arc<State>, input: Input, access: Session) -> Result<Reply> {
    let request = PasswordRequest::parse(&input.body)?;
    let ip = input.ip.clone();
    let auth = state.read(move |db| access.authorize(db, &input)).await?;
    state
        .change_password(auth, request.current_password, request.password, ip)
        .await?;
    Ok(Reply::signed_out(&state.config))
}

async fn forgot_password(state: Arc<State>, input: Input, _: Public) -> Result<Reply> {
    let started = std::time::Instant::now();
    let result = async {
        let b = &input.body;
        v::fields(b, &["email"])?;
        let email = v::email(b, "email")?.to_owned();
        let (ip, site) = (input.ip, input.site);
        state
            .write(Changes::Nothing, move |db| {
                db.throttle_ip("forgot-ip", &ip, 20, 3600000)?;
                db.throttle(&format!("forgot:email:{email}"), 5, 3600000)?;
                if let Err(error) = db.recovery(&email, &site) {
                    // Account-specific queue state must not change the public response. Operators
                    // still receive the sanitized failure through the structured event stream.
                    crate::foundation::observability::event(
                        "error",
                        "account.recovery_failed",
                        serde_json::json!({"error":error.code}),
                    );
                }
                Ok(())
            })
            .await?;
        Ok(Reply::status(serde_json::json!({"ok":true}), 202))
    }
    .await;
    crate::accounts::refused_after(started).await?;
    result
}

async fn reset_password(state: Arc<State>, input: Input, _: Public) -> Result<Reply> {
    let request = ResetRequest::parse(&input.body)?;
    let ip = input.ip;
    state
        .write(Changes::Nothing, move |db| {
            db.throttle_ip("reset-ip", &ip, 30, 3600000)
        })
        .await?;
    state
        .reset_password(request.token, request.password, input.site)
        .await?;
    Ok(Reply::ok())
}
