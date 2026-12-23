//! Who is signed in, and which DSP they are looking at.
use crate::{
    Error, Result,
    accounts::{
        Context,
        api::types::{DspView, RoleSummary, SessionResponse},
    },
    db::Store,
    ensure,
    foundation::{
        config::{ProviderMode, Site},
        validate as v,
    },
    server::http::{
        input::{Input, Reply},
        route::{Anyone, Public, Route, Session, User, read, write},
    },
    tenancy::{
        api::types::{SiteDsp, SiteInfo, SiteKind},
        roles,
    },
};

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/site", Public, site),
        read("/api/session", Session, session),
        read("/api/session/dsp", Session, dsp_here),
        // Its one write is the visit in the log, which no cached read uses.
        write("/api/session/dsp", Session, open_dsp).bookkeeping(),
    ]
}

// Which address the dashboard was loaded from, before anyone signs in there.
fn site(db: &Store, _: &Anyone, input: &Input) -> Result<Reply> {
    let (kind, dsp) = match &input.site {
        Site::Admin => (SiteKind::Admin, None),
        Site::Invite => (SiteKind::Invite, None),
        Site::Dsp(code) => (
            SiteKind::Dsp,
            db.dsp_at(code)?.map(|dsp| SiteDsp {
                id: dsp.id,
                code: code.clone(),
            }),
        ),
    };
    Reply::of(&SiteInfo {
        kind,
        dsp,
        dsp_address: db.config.dsp_origin.clone(),
        page_sources: Some(crate::manifest::registry().page_sources_set(&db.config))
            .filter(|set| !set.is_empty()),
    })
}

fn session(db: &Store, user: &User, _: &Input) -> Result<Reply> {
    let security = db.security_status(user)?;
    let verified = !security.required || security.verified;
    let dsps = if verified {
        summaries(db, user)?
    } else {
        Vec::new()
    };
    // A platform owner sees every custom feature; anyone else, their DSPs' own.
    let sees = |owner: &str| {
        user.user.platform_owner
            || dsps
                .iter()
                .any(|summary| summary.dsp.custom_id.as_deref() == Some(owner))
    };
    let custom_sources = verified
        && crate::manifest::registry()
            .page_sources()
            .any(|(feature, _)| feature.owner.is_some_and(sees));
    Reply::of(&SessionResponse {
        user: user.user.clone(),
        csrf: user.csrf.clone(),
        dsps,
        platform_frontend: (user.user.platform_owner
            && verified
            && crate::manifest::registry()
                .features
                .iter()
                .any(|feature| feature.owner.is_some()))
        .then(|| crate::server::http::custom_frontend(user.state, "platform"))
        .flatten()
        .map(|(url, _)| url),
        custom_sources,
        development: db.config.development,
        environment: db.config.environment,
        release: db.config.release.clone(),
        provider_mode: if db.config.fixture {
            ProviderMode::Fixture
        } else {
            ProviderMode::Native
        },
        source: db.config.source.clone(),
        security,
        read_only: crate::accounts::browser::read_only(user),
    })
}

// The view of the DSP whose address this is, for the page served there to hold
// (`server::http::first`). Nobody has opened it yet: the dashboard says so as it does, by
// `open_dsp`, which alone logs the visit.
fn dsp_here(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    let here = match &input.site {
        Site::Dsp(code) => db.dsp_at(code)?,
        _ => None,
    };
    let dsp = here.ok_or_else(|| Error::new("not_found", 404))?;
    view(db, user, db.context(user, &dsp.id, roles::ACCESS)?)
}

// Opens a DSP for whoever goes to it, noting the visit.
fn open_dsp(db: &Store, user: &User, input: &Input) -> Result<Reply> {
    let b = &input.body;
    let mut a = (**user).clone();
    v::fields(b, &["dspId", "roleId"])?;
    let platform = a.user.platform_owner;
    // Only a platform owner may look through a role other than their own.
    if !b["roleId"].is_null() {
        ensure(platform, "permission_denied", 403)?;
        a.preview = Some(v::text(b, "roleId", 1, 100)?.to_owned());
    }
    let c = db.context(&a, v::text(b, "dspId", 1, 100)?, roles::ACCESS)?;
    // A platform owner opening the DSP as their own account there opens it as that person, with
    // the access a platform owner has, which the log says of the visit.
    let action = if c.linked() {
        "dsp.linked_view_opened"
    } else if platform {
        "dsp.owner_view_opened"
    } else {
        "dsp.view_opened"
    };
    let previewed = if a.preview.is_some() {
        &c.role_name
    } else {
        ""
    };
    if !crate::accounts::browser::read_only(&a) {
        db.audit_visit(c.actor(), c.dsp.id.as_str(), action, previewed)?;
    }
    view(db, user, c)
}

// Answers with the signed view token every DSP route then expects as a header.
fn view(db: &Store, user: &User, c: Context) -> Result<Reply> {
    let summary = |role: crate::accounts::api::types::Role| RoleSummary {
        id: role.id,
        name: role.name,
        owner: role.owner,
    };
    let roles = if user.user.platform_owner {
        Some(db.roles(&c.dsp.id)?.into_iter().map(summary).collect())
    } else {
        None
    };
    let acting_role = if c.linked() {
        db.grant(c.actor(), &c.dsp.id)?.map(|grant| grant.name)
    } else {
        None
    };
    let held = if c.owner {
        roles::all()
    } else {
        c.permissions.clone()
    };
    let preferences = db.preferences(
        &c.dsp.id,
        c.actor(),
        crate::accounts::preferences::shown(&c),
    )?;
    Reply::of(&DspView {
        custom: crate::tenancy::custom::view(db, user.state, &c)?,
        token: db.view_token(&c),
        profile: db.profile(&c.dsp.id)?,
        permissions: c.visible(&held).cloned().collect(),
        features: c.features.clone(),
        role: RoleSummary {
            id: c.role,
            name: c.role_name,
            owner: c.owner,
        },
        preferences,
        acting: c.acting,
        acting_role,
        dsp: c.dsp,
        roles,
    })
}

// Authorization still runs on every request; keys cannot share membership-specific listings.
pub(crate) fn summaries(
    db: &Store,
    user: &User,
) -> Result<Vec<crate::accounts::api::types::DspSummary>> {
    user.state.read_cache.read(
        crate::server::cache::Scope::listings(),
        format!(
            "dsps:{}:{}:{}",
            user.actor(),
            user.user.platform_owner,
            user.scope.as_deref().unwrap_or("")
        ),
        user.state
            .data_revision
            .load(std::sync::atomic::Ordering::Relaxed),
        || db.dsps(user),
    )
}
