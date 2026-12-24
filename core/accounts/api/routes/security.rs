use crate::{
    Code, Result,
    accounts::LinkProof,
    db::Store,
    ensure,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, optional},
        route::{Grant, PlatformOwner, Route, Session, User, async_post, read, write},
    },
};
use serde_json::json;

const RECOVERY_CODE_FORMAT: &str = "grouped-v1";

fn ensure_recovery_code_format(input: &Input) -> Result<()> {
    ensure(
        input.header("x-dispatch-recovery-code-format") == RECOVERY_CODE_FORMAT,
        "browser_update_required",
        409,
    )
}

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/auth/security/status", Session, status),
        read("/api/auth/security/passkeys", Session, passkeys),
        write(
            "/api/auth/security/passkeys/register/start",
            Session,
            passkey_register_start,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/passkeys/register/finish",
            Session,
            passkey_register_finish,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/passkeys/verify/start",
            Session,
            passkey_verify_start,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/passkeys/verify/finish",
            Session,
            passkey_verify_finish,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/passkeys/{id}/remove",
            Session,
            remove_passkey,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/authenticator/register/start",
            Session,
            authenticator_register_start,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/authenticator/register/finish",
            Session,
            authenticator_register_finish,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/authenticator/verify",
            Session,
            authenticator_verify,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/authenticator/remove",
            Session,
            remove_authenticator,
        )
        .bookkeeping(),
        write("/api/auth/security/recover", Session, recover).bookkeeping(),
        write("/api/auth/security/recovery-codes", Session, recovery_codes).bookkeeping(),
        read("/api/auth/security/sessions", Session, sessions),
        write("/api/auth/security/sessions/{id}/revoke", Session, revoke).bookkeeping(),
        write(
            "/api/auth/security/sessions/revoke-others",
            Session,
            revoke_others,
        )
        .bookkeeping(),
        write(
            "/api/auth/security/sessions/revoke-all",
            Session,
            revoke_all,
        )
        .bookkeeping(),
        async_post("/api/auth/security/reauthenticate", Session, reauthenticate),
        read("/api/auth/security/link", PlatformOwner, link),
        async_post("/api/auth/security/link/add", PlatformOwner, add_link),
        write("/api/auth/security/link/remove", PlatformOwner, remove_link),
    ]
}

fn link(db: &Store, owner: &User, _: &Input) -> Result<Reply> {
    db.ensure_mfa(owner)?;
    Reply::of(&db.account_link(owner.actor())?)
}

async fn add_link(
    state: std::sync::Arc<crate::State>,
    input: Input,
    access: PlatformOwner,
) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["dspId", "email", "password", "code"])?;
    let proof = LinkProof {
        dsp: v::text(b, "dspId", 1, 100)?.to_owned(),
        email: v::email(b, "email")?,
        password: v::text(b, "password", 1, 128)?.to_owned(),
        code: optional(b, "code", |b, key| v::text(b, key, 6, 6).map(str::to_owned))?,
        ip: input.ip.clone(),
    };
    let auth = state
        .read(move |db| {
            let auth = access.authorize(db, &input)?;
            db.ensure_recent(&auth)?;
            Ok(auth)
        })
        .await?;
    state.link_account(auth, proof).await?;
    Ok(Reply::ok())
}

fn remove_link(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.ensure_recent(owner)?;
    db.unlink_account(owner)?;
    Ok(Reply::ok())
}

async fn reauthenticate(
    state: std::sync::Arc<crate::State>,
    input: Input,
    access: Session,
) -> Result<Reply> {
    v::fields(&input.body, &["password"])?;
    let password = v::text(&input.body, "password", 1, 128)?.to_owned();
    let ip = input.ip.clone();
    let auth = state.read(move |db| access.authorize(db, &input)).await?;
    state.reauthenticate(auth, password, ip).await?;
    Ok(Reply::ok())
}

fn status(db: &Store, user: &User, _: &Input) -> Result<Reply> {
    Reply::of(&db.security_status(user)?)
}

fn passkeys(db: &Store, user: &User, _: &Input) -> Result<Reply> {
    db.ensure_mfa(user)?;
    Reply::of(&db.passkey_list(user)?)
}

fn passkey_register_start(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    Ok(Reply::json(db.passkey_register_start(user)?))
}

fn passkey_register_finish(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["credential", "name"])?;
    ensure_recovery_code_format(input)?;
    let name = v::text(&input.body, "name", 1, 60)?;
    let codes = db.passkey_register_finish(user, input.body["credential"].clone(), name)?;
    Ok(Reply::json(json!({"codes":codes})))
}

fn passkey_verify_start(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    Ok(Reply::json(db.passkey_verify_start(user)?))
}

fn passkey_verify_finish(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["credential"])?;
    db.passkey_verify_finish(user, input.body["credential"].clone())
        .map_err(|error| db.second_factor_refused(user, "passkey", Code::PasskeyFailed, error))?;
    Ok(Reply::ok())
}

fn remove_passkey(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.remove_passkey(user, input.param("id"))?;
    Ok(Reply::ok())
}

fn authenticator_register_start(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    Reply::of(&db.authenticator_register_start(user)?)
}

fn authenticator_register_finish(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["code"])?;
    ensure_recovery_code_format(input)?;
    let code = v::text(&input.body, "code", 6, 6)?;
    let codes = db.authenticator_register_finish(user, code)?;
    Ok(Reply::json(json!({"codes":codes})))
}

fn authenticator_verify(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["code"])?;
    let code = v::text(&input.body, "code", 6, 6)?;
    db.authenticator_verify(user, code).map_err(|error| {
        db.second_factor_refused(user, "authenticator", Code::InvalidAuthenticatorCode, error)
    })?;
    Ok(Reply::ok())
}

fn remove_authenticator(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.remove_authenticator(user)?;
    Ok(Reply::ok())
}

fn recover(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["code"])?;
    let code = v::text(&input.body, "code", 1, 64)?;
    db.use_recovery_code(user, code).map_err(|error| {
        db.second_factor_refused(user, "recovery code", Code::InvalidRecoveryCode, error)
    })?;
    Ok(Reply::ok())
}

fn recovery_codes(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    ensure_recovery_code_format(input)?;
    Ok(Reply::json(json!({"codes":db.new_recovery_codes(user)?})))
}

fn sessions(db: &Store, user: &User, _: &Input) -> Result<Reply> {
    db.ensure_mfa(user)?;
    Reply::of(&db.account_sessions(user)?)
}

fn revoke(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.ensure_recent(user)?;
    db.revoke_session(user, input.param("id"))?;
    Ok(Reply::ok())
}

fn revoke_others(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.ensure_recent(user)?;
    db.revoke_other_sessions(user)?;
    db.audit_account(
        &user.user,
        user.scope.as_deref(),
        "account.other_sessions_revoked",
        "",
    )?;
    Ok(Reply::ok())
}

fn revoke_all(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    db.ensure_recent(user)?;
    let people = db.people(user)?;
    people.transaction(|| {
        people.exec("DELETE FROM sessions WHERE user_id=?", [&user.user.id])?;
        db.audit_account(
            &user.user,
            user.scope.as_deref(),
            "account.all_sessions_revoked",
            "",
        )
    })?;
    Ok(Reply::signed_out(&user.state.config))
}
