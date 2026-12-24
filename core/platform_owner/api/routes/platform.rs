//! What only a platform owner sees: every DSP, the platform's health and diagnostics.
use crate::{
    Changes, Code, Result, State,
    accounts::Auth,
    db::{Store, iso},
    ensure,
    foundation::validate as v,
    platform_owner::api::types::{
        BrowserHealth, DiagnosticsRuntime, DspFeatures, DspVisibility, PlatformDiagnostics,
        PlatformHealth, Visibility,
    },
    server::{
        http::{
            input::{Input, Reply, optional},
            route::{Grant, PlatformOwner, Route, User, async_post, read, write},
        },
        mail, operations,
    },
    tenancy::{
        deletion, roles,
        switches::switching::{self, Asked},
    },
};
use serde_json::{Value, json};
use std::sync::Arc;

const TEST_DSPS: &str = "SELECT d.id,d.name,d.status FROM dsps d WHERE EXISTS \
    (SELECT 1 FROM audit a WHERE a.dsp_id=d.id AND a.action='diagnostics.fixtures_loaded') \
    ORDER BY d.created_at DESC";

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/platform/dsps", PlatformOwner, dsps),
        write("/api/platform/dsps", PlatformOwner, create_dsp).invalidates_schedules(),
        write("/api/platform/dsps/{id}/retry", PlatformOwner, retry_dsp).invalidates_schedules(),
        async_post(
            "/api/platform/dsps/{id}/disable",
            PlatformOwner,
            disable_dsp,
        ),
        async_post("/api/platform/dsps/{id}/enable", PlatformOwner, enable_dsp),
        async_post("/api/platform/dsps/{id}/delete", PlatformOwner, delete_dsp),
        async_post(
            "/api/platform/dsps/{id}/support-visibility",
            PlatformOwner,
            set_support_visibility,
        ),
        async_post("/api/platform/dsps/{id}/code", PlatformOwner, set_code),
        async_post(
            "/api/platform/dsps/{id}/custom-id",
            PlatformOwner,
            set_custom_id,
        ),
        read(
            "/api/platform/dsps/{id}/features",
            PlatformOwner,
            dsp_features,
        ),
        async_post(
            "/api/platform/dsps/{id}/features",
            PlatformOwner,
            set_feature,
        ),
        write(
            "/api/platform/dsps/{id}/features/visibility",
            PlatformOwner,
            set_visibility,
        ),
        read(
            "/api/platform/dsps/{id}/beta-testers",
            PlatformOwner,
            beta_testers,
        ),
        write(
            "/api/platform/dsps/{id}/beta-testers",
            PlatformOwner,
            add_beta_testers,
        ),
        write(
            "/api/platform/dsps/{id}/beta-testers/{user}/remove",
            PlatformOwner,
            remove_beta_tester,
        ),
        write(
            "/api/platform/dsps/{id}/ai-support",
            PlatformOwner,
            show_ai_support,
        ),
        read("/api/platform/health", PlatformOwner, health),
        read("/api/platform/mail", PlatformOwner, mail_log),
        write("/api/platform/mail/{id}/retry", PlatformOwner, retry_mail),
        write(
            "/api/platform/mail/{id}/discard",
            PlatformOwner,
            discard_mail,
        ),
        read("/api/platform/diagnostics", PlatformOwner, diagnostics),
        write("/api/platform/diagnostics", PlatformOwner, load_test_dsp),
    ]
}

fn dsps(db: &Store, owner: &User, _: &Input) -> Result<Reply> {
    Reply::of(&crate::tenancy::api::routes::summaries(db, owner)?)
}

// A DSP is created either by name, or for an invited owner who then names it.
fn create_dsp(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["name", "timezone", "ownerEmail"])?;
    ensure(
        b.get("name").is_some() || b.get("ownerEmail").is_some(),
        "invalid_input",
        400,
    )?;
    let given = optional(b, "name", |b, key| v::name(b, key, 100))?;
    let named = given.is_some();
    let name = given.unwrap_or_else(|| "New DSP".into());
    let tz = optional(b, "timezone", v::timezone)?.unwrap_or_else(|| "UTC".into());
    let email = optional(b, "ownerEmail", v::email)?;
    if email.is_some() {
        ensure(db.config.mail_available(), "email_unavailable", 503)?;
    }
    let dsp = db.new_dsp(&name, &tz, owner.actor(), false)?;
    let id = dsp.id.as_str();
    if !named {
        db.set_profile(id, json!({"setupRequired":true}))?;
    }
    let mut out = json!({"dsp":dsp});
    if let Some(email) = email {
        db.platform.transaction(|| {
            let c = db.context(owner, id, roles::ACCESS)?;
            let raw = db.invite(&c, &email, &db.owner_role(id)?)?;
            db.invitation_mail(&c.acting, &email, &name, "Owner", &raw, !named)
        })?;
        out["invitation"] = json!({"email":email,"status":"queued"});
    }
    Ok(Reply::status(out, 201))
}

fn retry_dsp(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    let id = input.param("id");
    let retried = db.provision(id);
    // A retry refused before it began isn't one; one that failed again is, with its error.
    let refused = retried
        .as_ref()
        .is_err_and(|error| error.is_any(&[Code::DspNotFound, Code::DspAlreadyInitialized]));
    if !refused {
        let failed = retried.as_ref().err().map(|error| error.code.clone());
        db.audit_with(
            Some(&owner.user.id),
            Some(id),
            "dsp.setup_retried",
            "",
            None,
            &failed
                .map(|code| vec![("error", None, Some(code))])
                .unwrap_or_default(),
        )?;
    }
    retried?;
    Reply::of(&db.find_dsp(id)?)
}

// The changes below close the DSP's browsers once the database step has
// succeeded, which is why they are async.
async fn change_dsp(
    state: Arc<State>,
    input: Input,
    access: PlatformOwner,
    closes_browsers: bool,
    change: fn(&Store, &str, &Auth, &Value) -> Result<Value>,
) -> Result<Reply> {
    let id = input.param("id").to_owned();
    let dsp = id.clone();
    let result = state
        .write(Changes::Everything, move |db| {
            let owner = access.authorize(db, &input)?;
            change(db, &dsp, &owner, &input.body)
        })
        .await?;
    if closes_browsers {
        state.browsers.revoke(&id).await;
    }
    Ok(Reply::json(result))
}

// Disabling a DSP stops all it runs, its collections first, and signs its people out; enabling
// it turns all of it back on as it was. Each asks the owner to have verified who they are
// recently, in the same step.
async fn disable_dsp(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    change_dsp(state, input, access, true, |db, dsp, owner, b| {
        v::fields(b, &[])?;
        db.ensure_recent(owner)?;
        let row = db.set_enabled(dsp, false, owner.user.id.as_str())?;
        db.cancel_dsp(dsp)?;
        Ok(json!(row))
    })
    .await
}

async fn enable_dsp(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    change_dsp(state, input, access, false, |db, dsp, owner, b| {
        v::fields(b, &[])?;
        db.ensure_recent(owner)?;
        Ok(json!(db.set_enabled(dsp, true, owner.user.id.as_str())?))
    })
    .await
}

// Deleting a disabled DSP deletes everything of it for good, once the owner has typed its name
// and verified who they are recently: checked in each turn the delete takes.
async fn delete_dsp(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    let id = input.param("id").to_owned();
    deletion::delete(&state, &id, move |db| {
        let owner = access.authorize(db, &input)?;
        Ok((typed_name(db, &owner, &input)?, owner.user.id.clone()))
    })
    .await?;
    Ok(Reply::json(json!({"ok": true})))
}

/// The DSP's name, as the owner typed it to delete the DSP, once they've verified who they are
/// recently.
fn typed_name(db: &Store, owner: &Auth, input: &Input) -> Result<String> {
    v::fields(&input.body, &["name"])?;
    db.ensure_recent(owner)?;
    Ok(v::text(&input.body, "name", 1, 256)?.to_owned())
}

async fn set_support_visibility(
    state: Arc<State>,
    input: Input,
    access: PlatformOwner,
) -> Result<Reply> {
    change_dsp(state, input, access, false, |db, dsp, owner, b| {
        v::fields(b, &["visible"])?;
        let visible = v::boolean(b, "visible")?;
        db.find_dsp(dsp)?;
        db.set_profile(dsp, json!({"supportVisible":visible}))?;
        let detail = if visible { "shown" } else { "hidden" };
        db.audit(
            Some(owner.user.id.as_str()),
            Some(dsp),
            "dsp.support_visibility_changed",
            detail,
        )?;
        Ok(json!({"ok":true}))
    })
    .await
}

// Gives a DSP a short code, or another one, which moves it to that address: its members
// sign in there from then on.
async fn set_code(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    change_dsp(state, input, access, false, |db, dsp, owner, b| {
        v::fields(b, &["code"])?;
        let code = v::text(b, "code", 1, 16)?.trim().to_ascii_lowercase();
        let before = db.find_dsp(dsp)?.code;
        // Recorded with the change, and kept only if the code is taken: its profile last.
        db.platform.transaction(|| {
            db.audit_with(
                Some(owner.user.id.as_str()),
                Some(dsp),
                "dsp.code_changed",
                &code,
                None,
                &[("code", before, Some(code.clone()))],
            )?;
            db.set_code(dsp, &code)
        })?;
        Ok(json!(db.find_dsp(dsp)?))
    })
    .await
}

// Gives a DSP off Production a known custom ID in place of its random one: a demo or test DSP,
// or a Dev DSP standing in for a Production one, so the custom features its folder holds show.
async fn set_custom_id(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    change_dsp(state, input, access, false, |db, dsp, owner, b| {
        v::fields(b, &["customId"])?;
        let id = v::text(b, "customId", 1, 16)?.trim().to_ascii_lowercase();
        let before = db.find_dsp(dsp)?.custom_id;
        db.platform.transaction(|| {
            db.audit_with(
                Some(owner.user.id.as_str()),
                Some(dsp),
                "dsp.custom_id_changed",
                &id,
                None,
                &[("customId", before, Some(id.clone()))],
            )?;
            db.set_custom_id(dsp, &id)
        })?;
        Ok(json!(db.find_dsp(dsp)?))
    })
    .await
}

fn dsp_features(db: &Store, _: &User, input: &Input) -> Result<Reply> {
    Reply::of(&db.feature_report(input.param("id"))?)
}

/// Shows a feature to the DSP's members, puts it in beta there, or hides it from them; it
/// keeps running either way.
fn set_visibility(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["feature", "visibility"])?;
    let feature = v::text(b, "feature", 1, 40)?;
    let visibility: Visibility = serde_json::from_value(b["visibility"].clone())?;
    Reply::of(&DspVisibility::from(db.set_visibility(
        input.param("id"),
        feature,
        visibility,
        owner.actor(),
    )?))
}

/// The DSP's people, its beta testers among them.
fn beta_testers(db: &Store, _: &User, input: &Input) -> Result<Reply> {
    Reply::of(&db.beta_testers(input.param("id"))?)
}

/// Makes some of the DSP's people its beta testers, by their accounts' IDs.
fn add_beta_testers(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    let b = &input.body;
    v::fields(b, &["users"])?;
    let users: Vec<String> = serde_json::from_value(b["users"].clone())?;
    v::ids(&users, 500)?;
    Reply::of(&db.add_beta_testers(input.param("id"), &users, owner.actor())?)
}

/// Stops one of the DSP's people testing what is in beta there.
fn remove_beta_tester(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    Reply::of(&db.remove_beta_tester(input.param("id"), input.param("user"), owner.actor())?)
}

/// Hides the AI Support button from the DSP's members, or shows it to them again.
fn show_ai_support(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["shown"])?;
    let shown = v::boolean(&input.body, "shown")?;
    Reply::of(&db.show_ai_support(input.param("id"), shown, owner.actor())?)
}

async fn set_feature(state: Arc<State>, input: Input, access: PlatformOwner) -> Result<Reply> {
    let id = input.param("id").to_owned();
    let switched = switching::switch(&state, &id, move |db| {
        let owner = access.authorize(db, &input)?;
        let b = &input.body;
        v::fields(b, &["feature", "enabled"])?;
        Ok(Asked {
            feature: v::text(b, "feature", 1, 40)?.to_owned(),
            enabled: v::boolean(b, "enabled")?,
            agent: crate::accounts::browser::agent(&owner),
            actor: owner.user.id.clone(),
        })
    })
    .await?;
    Reply::of(&DspFeatures::from(switched))
}

fn mail_log(db: &Store, _: &User, _: &Input) -> Result<Reply> {
    Reply::of(&crate::server::mail::log(db)?)
}
fn retry_mail(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    crate::server::mail::retry(db, &owner.user.id, input.param("id"))?;
    Reply::of(&json!({ "ok": true }))
}
fn discard_mail(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    crate::server::mail::discard(db, &owner.user.id, input.param("id"))?;
    Reply::of(&json!({ "ok": true }))
}
fn health(db: &Store, owner: &User, _: &Input) -> Result<Reply> {
    let state = owner.state;
    Reply::of(&PlatformHealth {
        release: db.config.release.clone(),
        browsers: BrowserHealth {
            active: state.browsers.running(),
            capacity: db.config.browser_capacity,
            memory: state.browsers.admission(),
        },
        mail: mail::health(db, state)?,
    })
}

fn diagnostics(db: &Store, owner: &User, _: &Input) -> Result<Reply> {
    Reply::of(&diagnostics_report(db, owner.state)?)
}

fn load_test_dsp(db: &Store, owner: &User, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &[])?;
    ensure(
        db.config.development || db.config.environment.is_preview(),
        "test_dsps_unavailable",
        409,
    )?;
    let name = format!("Test DSP {}", iso());
    let dsp = db.new_dsp(&name, "America/Chicago", owner.actor(), false)?;
    let id = dsp.id.as_str();
    db.enable_all_features(id)?;
    operations::demo(db, id, "America/Chicago")?;
    db.audit(
        Some(owner.actor()),
        Some(id),
        "diagnostics.fixtures_loaded",
        "",
    )?;
    Reply::of(&diagnostics_report(db, owner.state)?)
}

fn diagnostics_report(db: &Store, state: &State) -> Result<PlatformDiagnostics> {
    let memory = operations::memory();
    Ok(PlatformDiagnostics {
        enabled: db.config.development || db.config.environment.is_preview(),
        storage_available_bytes: operations::available_space(&db.config.root)?,
        runtime: DiagnosticsRuntime {
            name: "Shared platform (Rust)".into(),
            memory_bytes: memory.0 + memory.1,
            core_memory_bytes: memory.0,
            worker_memory_bytes: memory.1,
            browsers: state.browsers.running(),
        },
        dsps: db.platform.query_as(TEST_DSPS, [])?,
    })
}
