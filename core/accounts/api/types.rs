use crate::{
    Result,
    collection::api::types::ConnectionStatus,
    db::{FromRow, Row},
    foundation::config::{Environment, ProviderMode},
    server::api::types::Presence,
    tenancy::api::types::{DspStatus, OwnerStatus},
    text_enum,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct PublicUser {
    pub id: String,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub platform_owner: bool,
}
/// The name a DSP knows every platform owner by, never their own.
pub const PLATFORM_SUPPORT: &str = "Platform support";
impl PublicUser {
    pub fn name(&self) -> String {
        format!("{} {}", self.first_name, self.last_name)
    }
    /// A platform owner's account as a DSP knows it, its `name` `PLATFORM_SUPPORT`.
    pub fn as_support(&self) -> Self {
        Self {
            first_name: "Platform".to_owned(),
            last_name: "support".to_owned(),
            ..self.clone()
        }
    }
}
impl FromRow for PublicUser {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            email: row.get("email")?,
            first_name: row.get("first_name")?,
            last_name: row.get("last_name")?,
            platform_owner: row.get("platform_owner")?,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Dsp {
    pub id: String,
    pub name: String,
    pub environment: Environment,
    pub status: DspStatus,
    pub timezone: String,
    pub permanent: bool,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub revision: i64,
    pub created_at: String,
    /// Its short code, which names its address, in lowercase: none until it is set up.
    pub code: Option<String>,
    /// The ID its custom features are owned by, which names their folder: none until the
    /// platform owner gives it one.
    pub custom_id: Option<String>,
}
impl FromRow for Dsp {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            environment: row.get("environment")?,
            status: row.get("status")?,
            timezone: row.get("timezone")?,
            permanent: row.get("permanent")?,
            revision: row.get("revision")?,
            created_at: row.get("created_at")?,
            code: row.get("code")?,
            custom_id: row.get("custom_id")?,
        })
    }
}
/// A DSP as the session lists it: who owns it, the caller's role, and its collection state.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct DspSummary {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub custom_features: Option<Vec<String>>,
    #[serde(flatten)]
    pub dsp: Dsp,
    pub profile: DspProfile,
    pub owner_email: Option<String>,
    pub owner_status: OwnerStatus,
    /// Every connection's state, by provider.
    pub connections: BTreeMap<String, ConnectionStatus>,
    pub last_collection: Option<String>,
    /// The next scheduled collection, if a schedule is enabled.
    pub next_collection: Option<String>,
    pub role: Option<String>,
    /// The features the DSP has (`features`).
    pub features: Vec<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub members: i64,
}
/// One queued email as platform Diagnostics lists it. What it was for is known only for
/// mail queued since the outbox recorded it; an invitation's row lasts as long as the
/// invitation does.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct MailMessage {
    pub id: String,
    /// `invitation`, `reset`, or none for older mail.
    pub kind: Option<String>,
    /// `pending`, `sent` or `failed`.
    pub status: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub attempts: i64,
    pub queued_at: Option<String>,
    pub sent_at: Option<String>,
    pub last_attempt_at: Option<String>,
    /// When a pending message is tried next.
    pub next_attempt_at: Option<String>,
    pub last_error: Option<String>,
    pub recipient: Option<String>,
    pub role: Option<String>,
    /// The invitation is for the DSP's owner, who also sets the DSP up.
    pub owner: bool,
    pub dsp_name: Option<String>,
    /// Who invited them; none when a platform owner did.
    pub invited_by: Option<String>,
    pub accepted_at: Option<String>,
    /// Owner invitations only: the DSP's setup is finished.
    pub setup_complete: Option<bool>,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Member {
    pub id: String,
    pub user_id: String,
    pub dsp_id: String,
    pub email: String,
    pub name: String,
    pub role: String,
    pub role_id: Option<String>,
    pub owner: bool,
    pub status: Presence,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct DspInvitation {
    pub email: String,
    /// None once its role was deleted, which an open invitation goes with.
    pub role: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub expires_at: i64,
    /// The list preserves SQLite's numeric 0/1 flag on the wire.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub accepted: i64,
}
impl FromRow for DspInvitation {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            email: row.get("email")?,
            role: row.get("role")?,
            expires_at: row.get("expiresAt")?,
            accepted: row.get("accepted")?,
        })
    }
}
/// A role as the team pages list it. The counts are only known to the list.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Role {
    pub id: String,
    pub name: String,
    pub owner: bool,
    pub permissions: Vec<String>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub members: Option<i64>,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub invitations: Option<i64>,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct RoleSummary {
    pub id: String,
    pub name: String,
    pub owner: bool,
}
/// How a member arranged the app's sidebar in a DSP: its pages by id in their order, and those
/// hidden. A page it doesn't name is listed where the app lists it; one named that the member
/// no longer has keeps its place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(default, deny_unknown_fields)]
pub struct SidebarArrangement {
    pub order: Vec<String>,
    pub hidden: Vec<String>,
}
/// One of a member's preferences in a DSP as their last save kept it: the revision that save
/// made, and its value, none when this release can't read it, as one a newer release kept.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct KeptPreference {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub revision: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "unknown"))]
    pub value: Option<serde_json::Value>,
}
/// What saving a preference answers: the revision it made; or, when it was made from another
/// revision than the one kept, what is kept now, to make the change again on.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(tag = "outcome", rename_all = "camelCase")]
pub enum PreferenceSaved {
    Saved {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        revision: i64,
    },
    Stale {
        current: KeptPreference,
    },
}
/// What opening a DSP answers with: the signed view token and what the role may do.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct DspView {
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub custom: Option<CustomFeatures>,
    pub dsp: Dsp,
    /// Who the session acts as here: whose name what they do carries, and who a page means
    /// by "you".
    pub acting: PublicUser,
    /// The name of the role the person a platform owner is linked to holds here, sent only to
    /// that platform owner: `role` is the access they have.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub acting_role: Option<String>,
    pub role: RoleSummary,
    /// What the role may do, within the DSP's features.
    pub permissions: Vec<String>,
    /// The features the DSP has; a page of another does not exist here.
    pub features: Vec<String>,
    pub token: String,
    pub profile: DspProfile,
    /// Every role of the DSP, sent only to a platform owner so they can look through one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub roles: Option<Vec<RoleSummary>>,
    /// The member's own preferences here, by id: each they have saved, of the features they
    /// have here and core's.
    pub preferences: BTreeMap<String, KeptPreference>,
}
#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct SessionResponse {
    pub user: PublicUser,
    pub csrf: String,
    pub dsps: Vec<DspSummary>,
    /// Private platform slots and labels, sent only to a verified platform owner.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub platform_frontend: Option<String>,
    /// Whether a custom feature this account sees loads outside sources, which the policy of a
    /// page loaded before signing in leaves out: the page loads again once they're in.
    pub custom_sources: bool,
    pub development: bool,
    pub environment: Environment,
    pub release: String,
    pub provider_mode: ProviderMode,
    pub source: RuntimeSource,
    pub security: SecurityStatus,
    /// Host-issued observation sessions can only inspect the dashboard.
    pub read_only: bool,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct SecurityStatus {
    pub enrolled: bool,
    pub required: bool,
    pub verified: bool,
    pub recent: bool,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub passkey_count: i64,
    pub authenticator: bool,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct PasskeySummary {
    pub id: String,
    pub name: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created_at: i64,
}
impl FromRow for PasskeySummary {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            created_at: row.get("created_at")?,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct AuthenticatorSetup {
    pub secret: String,
    pub qr_code: String,
}

/// What the running build was made from, so the dashboard can link its source.
#[derive(Clone, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct RuntimeSource {
    /// Set only on Production, which runs published releases.
    pub version: Option<String>,
    pub commit: Option<String>,
}

/// A platform owner's own account at one DSP, as their Settings shows it: inside that DSP what
/// they do is this person's.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct AccountLink {
    pub dsp_id: String,
    pub dsp_name: String,
    pub name: String,
    pub email: String,
    /// The role the DSP gives the account.
    pub role: String,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct AccountSession {
    pub id: String,
    pub current: bool,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created_at: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub expires_at: i64,
    pub device: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(default, rename_all = "camelCase")]
pub struct DspProfile {
    pub abbreviation: String,
    pub station_code: String,
    pub setup_required: bool,
    pub support_visible: bool,
    /// Always true, for one release after AI Support: a tab open since before opens no DSP without
    /// it, and after a rollback it hides the button from the DSP's members. Optional to the page, so
    /// a tab open as it goes for good opens one all the same.
    #[serde(skip_deserializing)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ai_support_hidden: Option<bool>,
}
impl Default for DspProfile {
    fn default() -> Self {
        Self {
            abbreviation: String::new(),
            station_code: String::new(),
            setup_required: false,
            support_visible: false,
            ai_support_hidden: Some(true),
        }
    }
}
text_enum! {
    pub enum UserStatus {
        Active => "active",
        Disabled => "disabled",
    }
}

/// One DSP's code-built features; absent from every other DSP's view.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct CustomFeatures {
    pub catalog: Vec<CustomFeature>,
    pub permissions: Vec<CustomPermission>,
    pub frontends: Vec<CustomFrontend>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
#[serde(rename_all = "lowercase")]
pub enum CustomKind {
    Page,
    Sub,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct CustomFeature {
    pub id: String,
    pub label: String,
    pub place: u16,
    pub kind: CustomKind,
    pub permissions: Vec<String>,
    pub requires: Vec<String>,
    pub page: Option<String>,
    pub tab: bool,
    pub connects: bool,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct CustomPermission {
    pub id: String,
    pub label: String,
    pub group: Option<String>,
    pub implied: Vec<String>,
    pub under: Option<String>,
}
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "core/accounts/api/generated/"))]
pub struct CustomFrontend {
    pub name: String,
    pub url: String,
    pub styles: Vec<String>,
    pub place: u16,
}
