use crate::collection::registry::Provider;
use crate::{
    Code, Error, Result,
    accounts::{
        Auth, Context,
        api::{
            requests::DspSetupRequest,
            types::{Dsp, DspProfile, DspSummary, Member},
        },
    },
    collection::api::types::ConnectionStatus,
    db::{self, FromRow, Row, Store, iso, now},
    ensure,
    foundation::{
        config::{Config, short_code},
        crypto,
    },
    manifest::registry,
    settings,
    tenancy::api::types::{DspStatus, OwnerStatus},
};
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;

/// Marks a DSP's database as holding its people: `own`, set when it is made, or `moved`, on one
/// whose people the platform's directory held before v0.0.29. A restore refuses a backup
/// where an active or disabled DSP has none.
pub(crate) const DIRECTORY: &str = "accounts.directory";
const INSERT_DSP: &str = "INSERT INTO dsps(id,name,environment,status,timezone,permanent,created_at,\
    custom_id) VALUES (?,?,?,'provisioning',?,?,?,?)";
// Who owns a DSP, from its directory: an active owner, else whoever holds the newest open
// owner invitation.
const OWNER_EMAIL: &str = "SELECT MIN(u.email) FROM memberships o JOIN users u ON u.id=o.user_id \
     WHERE o.dsp_id=? AND o.role='owner' AND u.status='active'";
const INVITE_EMAIL: &str = "SELECT email FROM invitations WHERE dsp_id=? AND role='owner' \
     AND used_at IS NULL AND expires_at>? ORDER BY expires_at DESC LIMIT 1";
const MEMBERS: &str = "SELECT m.id,m.user_id,m.dsp_id,u.email,u.first_name,u.last_name,\
    u.first_name||' '||u.last_name name,\
    COALESCE(r.name,m.role) role,r.id role_id,COALESCE(r.system,m.role='owner') owner \
    FROM memberships m JOIN users u ON u.id=m.user_id LEFT JOIN roles r ON r.id=m.role_id \
    WHERE m.dsp_id=? ORDER BY u.first_name,u.last_name";
const OWNER_COUNT: &str = "SELECT count(*) FROM memberships WHERE dsp_id=? AND role='owner'";
// Only an account with no membership left.
const REMOVABLE_ACCOUNT: &str = "SELECT id FROM users u WHERE id=? \
    AND NOT EXISTS (SELECT 1 FROM memberships WHERE user_id=u.id)";

/// A member as stored; who is online is added by the route.
pub struct MemberRow {
    pub id: String,
    pub user_id: String,
    pub dsp_id: String,
    pub email: String,
    pub first_name: String,
    pub last_name: String,
    pub name: String,
    pub role: String,
    pub role_id: Option<String>,
    pub owner: bool,
}
impl FromRow for MemberRow {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            user_id: row.get("user_id")?,
            dsp_id: row.get("dsp_id")?,
            email: row.get("email")?,
            first_name: row.get("first_name")?,
            last_name: row.get("last_name")?,
            name: row.get("name")?,
            role: row.get("role")?,
            role_id: row.get("role_id")?,
            owner: row.get("owner")?,
        })
    }
}
impl MemberRow {
    pub fn public(self, status: crate::server::api::types::Presence) -> Member {
        Member {
            id: self.id,
            user_id: self.user_id,
            dsp_id: self.dsp_id,
            email: self.email,
            name: self.name,
            role: self.role,
            role_id: self.role_id,
            owner: self.owner,
            status,
        }
    }
}
impl Store {
    pub fn find_dsp(&self, id: &str) -> Result<Dsp> {
        self.platform
            .one_as("SELECT * FROM dsps WHERE id=?", [id])?
            .ok_or_else(|| Error::new("dsp_not_found", 404))
    }
    /// Open views sign the DSP revision, so moving it on makes members pick up a change at once.
    pub(crate) fn expire_views(&self, dsp: &str) -> Result<()> {
        self.platform
            .exec("UPDATE dsps SET revision=revision+1 WHERE id=?", [dsp])?;
        Ok(())
    }
    /// The DSP of this environment whose address has short code `code`, if any has.
    pub fn dsp_at(&self, code: &str) -> Result<Option<Dsp>> {
        self.platform.one_as(
            "SELECT * FROM dsps WHERE code=? AND environment=?",
            params![code.to_ascii_lowercase(), self.config.environment],
        )
    }
    /// The DSP of this environment whose custom ID is `owner`, which owns the custom features
    /// in `features/custom/<owner>/`.
    pub fn dsp_owning(&self, owner: &str) -> Result<Option<Dsp>> {
        self.platform.one_as(
            "SELECT * FROM dsps WHERE custom_id=? AND environment=?",
            params![owner, self.config.environment],
        )
    }
    /// Gives a DSP the short code `code`, which then names its address: letters and digits,
    /// free, and not kept for the platform's own addresses. Its abbreviation is the code.
    pub fn set_code(&self, id: &str, code: &str) -> Result<String> {
        let code = code.trim().to_ascii_lowercase();
        ensure(short_code(&code), "invalid_short_code", 400)?;
        self.ensure_not_deleting(id)?;
        ensure(
            !self.config.reserved_code(&code)
                && self.platform.count(
                    "SELECT count(*) FROM dsps WHERE code=? AND id<>?",
                    [code.as_str(), id],
                )? == 0,
            "short_code_taken",
            409,
        )?;
        self.platform.exec(
            "UPDATE dsps SET code=?,revision=revision+1 WHERE id=?",
            [code.as_str(), id],
        )?;
        self.set_profile(id, json!({"abbreviation": code.to_ascii_uppercase()}))?;
        Ok(code)
    }
    /// Gives a DSP the custom ID `owner` in place of the random one it was made with, so it owns
    /// the custom features in `features/custom/<owner>/`: letters and digits, as a short code
    /// is, and free. Never in Production, where a DSP's ID stays the one it was made with; off
    /// it, the demo DSPs and tests take known IDs, and a Dev DSP the ID of the Production DSP it
    /// stands in for. Refused as `custom_feature_transfer_required` while a custom feature
    /// belongs to the ID it has, which would leave that feature's data.
    pub fn set_custom_id(&self, id: &str, owner: &str) -> Result<String> {
        ensure(
            !self.config.environment.is_production(),
            "custom_id_fixed",
            403,
        )?;
        let owner = owner.trim().to_ascii_lowercase();
        ensure(short_code(&owner), "invalid_custom_id", 400)?;
        self.ensure_not_deleting(id)?;
        let before = self.find_dsp(id)?.custom_id;
        let owns = |owner: Option<&str>| {
            registry()
                .features
                .iter()
                .any(|feature| feature.owner.is_some() && feature.owner == owner)
        };
        ensure(
            before.as_deref() == Some(owner.as_str()) || !owns(before.as_deref()),
            "custom_feature_transfer_required",
            409,
        )?;
        ensure(
            self.platform.count(
                "SELECT count(*) FROM dsps WHERE custom_id=? AND id<>?",
                [owner.as_str(), id],
            )? == 0,
            "custom_id_taken",
            409,
        )?;
        self.platform.exec(
            "UPDATE dsps SET custom_id=?,revision=revision+1 WHERE id=?",
            [owner.as_str(), id],
        )?;
        // Its custom features' tables and collectors, which it has from now on.
        if owns(Some(owner.as_str())) {
            self.migrate_dsp(id)?;
            self.open_collectors(id)?;
        }
        Ok(owner)
    }
    /// Whether `code` is free for a DSP to take as its short code.
    pub fn code_available(&self, code: &str) -> Result<bool> {
        let code = code.trim().to_ascii_lowercase();
        Ok(short_code(&code)
            && !self.config.reserved_code(&code)
            && self
                .platform
                .count("SELECT count(*) FROM dsps WHERE code=?", [&code])?
                == 0)
    }
    /// Gives each DSP set up before its short code named its address the code its
    /// abbreviation already is, when that is one and is free. Any other waits for the
    /// platform owner to give it one.
    pub fn backfill_codes(&self) -> Result<()> {
        let waiting: Vec<(String,)> = self.platform.query_as(
            "SELECT id FROM dsps WHERE code IS NULL AND environment=? \
             AND status IN ('active','suspended')",
            [self.config.environment],
        )?;
        for (id,) in waiting {
            let abbreviation = self.profile(&id)?.abbreviation;
            if self.code_available(&abbreviation)? {
                let code = self.set_code(&id, &abbreviation)?;
                crate::foundation::observability::event(
                    "info",
                    "dsp.code_assigned",
                    json!({"dspId": id, "code": code}),
                );
            }
        }
        Ok(())
    }
    /// A DSP that may collect, or have anything else act for it: active, and of the environment
    /// this backend serves. Work in the background checks it again in the turn it acts in, so
    /// work begun before the DSP was disabled does nothing after.
    pub fn ensure_dsp_active(&self, id: &str) -> Result<Dsp> {
        let dsp = self.find_dsp(id)?;
        ensure(self.serves(&dsp), "dsp_unavailable", 409)?;
        Ok(dsp)
    }
    /// Whether this backend serves the DSP `id`, as `ensure_dsp_active` asks: for upkeep to pass
    /// over one disabled since the pass began.
    pub fn serves_dsp(&self, id: &str) -> Result<bool> {
        Ok(self.serves(&self.find_dsp(id)?))
    }
    pub fn serves(&self, dsp: &Dsp) -> bool {
        dsp.status == DspStatus::Active && dsp.environment == self.config.environment
    }
    /// The DSPs this backend serves, active and of its environment, by name.
    pub fn served_dsps(&self) -> Result<Vec<Dsp>> {
        self.platform.query_as(
            "SELECT * FROM dsps WHERE environment=? AND status='active' \
             ORDER BY name COLLATE NOCASE",
            [self.config.environment],
        )
    }
    /// The names of the DSPs of `ids` there are, by id, whatever their status.
    pub fn dsp_names(&self, ids: &[&str]) -> Result<HashMap<String, String>> {
        let named: Vec<(String, String)> = self.platform.query_as(
            "SELECT id,name FROM dsps WHERE id IN (SELECT value FROM json_each(?))",
            [serde_json::to_string(ids)?],
        )?;
        Ok(named.into_iter().collect())
    }
    /// Whether the DSP `id` is there, in any state: none once it's deleted.
    pub fn dsp_exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .platform
            .count("SELECT count(*) FROM dsps WHERE id=?", [id])?
            > 0)
    }
    /// The IDs of the DSPs this backend serves, those whose upkeep runs: a disabled one's waits
    /// until it's enabled.
    pub fn served_ids(&self) -> Result<Vec<String>> {
        Ok(self.served_dsps()?.into_iter().map(|dsp| dsp.id).collect())
    }
    /// The DSPs whose data is kept: every active or disabled one, brought up to date as the
    /// server starts. Upkeep that acts for a DSP goes over the served ones (`served_ids`).
    pub fn kept_dsps(&self) -> Result<Vec<String>> {
        let dsps: Vec<(String,)> = self.platform.query_as(
            "SELECT id FROM dsps WHERE status IN ('active','suspended')",
            [],
        )?;
        Ok(dsps.into_iter().map(|(id,)| id).collect())
    }
    pub fn new_dsp(&self, name: &str, timezone: &str, actor: &str, permanent: bool) -> Result<Dsp> {
        self.new_dsp_as(&crypto::id("dsp")?, name, timezone, actor, permanent)
    }
    /// The same, under the ID `id`, as the development fixtures give theirs.
    pub fn new_dsp_as(
        &self,
        id: &str,
        name: &str,
        timezone: &str,
        actor: &str,
        permanent: bool,
    ) -> Result<Dsp> {
        ensure(
            crate::foundation::clock::zone(timezone).is_ok(),
            "invalid_timezone",
            400,
        )?;
        self.platform.exec(
            INSERT_DSP,
            params![
                id,
                name,
                self.config.environment,
                timezone,
                permanent,
                iso(),
                crypto::custom_id()?
            ],
        )?;
        self.seed_features(id)?;
        self.provision(id)?;
        self.audit(Some(actor), Some(id), "dsp.created", "")?;
        self.find_dsp(id)
    }
    pub fn provision(&self, id: &str) -> Result<()> {
        let dsp = self.find_dsp(id)?;
        ensure(
            [DspStatus::Provisioning, DspStatus::Failed].contains(&dsp.status),
            Code::DspAlreadyInitialized.as_str(),
            409,
        )?;
        let result = (|| {
            // Its directory begins with its default roles.
            let people = self.initialize_dsp(id)?;
            super::roles::seed(&people, id)?;
            people.set(DIRECTORY, &json!("own"))?;
            drop(people);
            self.initialize_collectors(id)?;
            for provider in Provider::all() {
                provider.collector().provision(self, id)?;
            }
            self.platform
                .exec("UPDATE dsps SET status='active' WHERE id=?", [id])?;
            Ok(())
        })();
        if result.is_err() {
            self.platform
                .exec("UPDATE dsps SET status='failed' WHERE id=?", [id])?;
        }
        result
    }
    /// The DSPs a session lists: every one for a platform owner, and for one of a DSP's
    /// people, the DSP whose directory holds their account.
    pub fn dsps(&self, a: &Auth) -> Result<Vec<DspSummary>> {
        let platform = a.user.platform_owner;
        let rows: Vec<Dsp> = self.platform.query_as(
            "SELECT * FROM dsps WHERE ?1 OR id=?2 ORDER BY permanent DESC,name",
            params![platform, a.scope],
        )?;
        let platform_email: Option<(Option<String>,)> = self.platform.one_as(
            "SELECT MIN(email) FROM users WHERE platform_owner=1 AND status='active'",
            [],
        )?;
        let platform_email = platform_email.and_then(|(email,)| email);
        let mut result = Vec::new();
        for dsp in rows {
            // A DSP still being provisioned, or that failed to be, has no directory yet.
            let opened = [DspStatus::Active, DspStatus::Suspended].contains(&dsp.status);
            let (mut owner_email, mut invite_email, mut member_role) = (None, None, None);
            let mut members = 0;
            if opened {
                let people = self.dsp(&dsp.id)?;
                let owner: Option<(Option<String>,)> = people.one_as(OWNER_EMAIL, [&dsp.id])?;
                owner_email = owner.and_then(|(email,)| email);
                let invite: Option<(String,)> =
                    people.one_as(INVITE_EMAIL, params![dsp.id, now()])?;
                invite_email = invite.map(|(email,)| email);
                members =
                    people.count("SELECT count(*) FROM memberships WHERE dsp_id=?", [&dsp.id])?;
                if !platform {
                    member_role = self.grant(&a.user.id, &dsp.id)?.map(|grant| grant.name);
                }
            }
            let owner = owner_email
                .as_deref()
                .or(platform_email.as_deref().filter(|_| dsp.permanent));
            let invite = invite_email.as_deref();
            let owner_status = if owner.is_some() {
                OwnerStatus::Active
            } else if invite.is_some() {
                OwnerStatus::Invited
            } else {
                OwnerStatus::Missing
            };
            // A member's list never names what is hidden from them, nor what is in beta there
            // unless they test it.
            let stored = self.stored_features(&dsp)?;
            let features = if platform {
                stored.features()
            } else {
                let tester = opened && self.beta_tester(&dsp.id, &a.user.id)?;
                stored.shown(tester)
            };
            let private: Vec<_> = crate::tenancy::catalog::catalog()
                .iter()
                .filter(|feature| {
                    feature.owner.is_some() && feature.owner == dsp.custom_id.as_deref()
                })
                .map(|feature| feature.id.to_owned())
                .collect();
            let mut summary = DspSummary {
                custom_features: (!private.is_empty()).then_some(private),
                features,
                members,
                profile: DspProfile::default(),
                owner_email: owner.or(invite).map(str::to_owned),
                owner_status,
                connections: std::collections::BTreeMap::new(),
                last_collection: None,
                next_collection: None,
                role: if platform {
                    Some("platform_owner".to_owned())
                } else {
                    member_role
                },
                dsp,
            };
            if opened {
                let id = &summary.dsp.id;
                summary.profile = self.profile(id)?;
                for provider in Provider::all() {
                    let status: Option<(ConnectionStatus,)> =
                        self.collector(id, provider)?.one_as(
                            "SELECT status FROM connections WHERE provider=?",
                            [provider.id()],
                        )?;
                    if let Some((status,)) = status {
                        summary.connections.insert(provider.id().to_owned(), status);
                    }
                }
                // The latest collection any keeper knows of.
                let owner = self.feature_owner(id)?;
                for keeper in registry()
                    .features
                    .iter()
                    .filter(|feature| feature.belongs_to(owner.as_deref()))
                    .flat_map(|feature| feature.keeps)
                {
                    let collected = keeper.last_collected(self, id)?;
                    summary.last_collection = summary.last_collection.take().max(collected);
                }
                let next: Option<(Option<String>,)> = self.dsp(id)?.one_as(
                    "SELECT MIN(next_run) FROM collection_schedules WHERE enabled=1 \
                    AND collection IN (SELECT value FROM json_each(?))",
                    [crate::collection::api::types::ScheduleCollection::known()?],
                )?;
                summary.next_collection = next.and_then(|(at,)| at);
            }
            result.push(summary);
        }
        Ok(result)
    }
    pub fn profile(&self, id: &str) -> Result<DspProfile> {
        Ok(serde_json::from_value(
            self.dsp(id)?.setting("dsp.profile", json!({}))?,
        )?)
    }
    /// Hides the AI Support button from a DSP's members, or shows it to them again. Only the
    /// button: their tickets stay as they are, and the platform owner always has it. Audited;
    /// open views expire, so members lose or regain it at once.
    pub fn show_ai_support(&self, id: &str, shown: bool, actor: &str) -> Result<DspProfile> {
        self.find_dsp(id)?;
        let profile = self.profile(id)?;
        if profile.ai_support_hidden != shown {
            return Ok(profile);
        }
        let profile = self.set_profile(id, json!({"aiSupportHidden": !shown}))?;
        self.platform.transaction(|| {
            let action = if shown {
                "dsp.ai_support_shown"
            } else {
                "dsp.ai_support_hidden"
            };
            self.audit(Some(actor), Some(id), action, "")?;
            self.expire_views(id)?;
            Ok(())
        })?;
        Ok(profile)
    }
    pub fn set_profile(&self, id: &str, changes: Value) -> Result<DspProfile> {
        let mut profile = serde_json::to_value(self.profile(id)?)?;
        for (k, v) in changes
            .as_object()
            .ok_or_else(|| Error::new("invalid_input", 400))?
        {
            profile[k] = v.clone();
        }
        let profile: DspProfile = serde_json::from_value(profile)?;
        self.dsp(id)?
            .set("dsp.profile", &serde_json::to_value(&profile)?)?;
        Ok(profile)
    }
    /// Native collection verification copies only its configured source account's scope
    /// into isolated preview state. Fixture URL codes and the source DSP stay unchanged.
    pub fn set_verification_profile(
        &self,
        id: &str,
        name: &str,
        timezone: &str,
        abbreviation: &str,
        station: &str,
    ) -> Result<()> {
        ensure(
            self.config.development && self.config.environment.is_preview() && !self.config.fixture,
            "support_verification_dev_only",
            403,
        )?;
        ensure(
            !name.trim().is_empty()
                && name.len() <= 256
                && !name.chars().any(char::is_control)
                && crate::foundation::clock::zone(timezone).is_ok()
                && (abbreviation.is_empty()
                    || crate::foundation::validate::token(abbreviation, 32))
                && (station.is_empty()
                    || ((3..=8).contains(&station.len())
                        && station
                            .bytes()
                            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit()))),
            "invalid_verification_reference",
            400,
        )?;
        self.ensure_dsp_active(id)?;
        self.platform.exec(
            "UPDATE dsps SET name=?,timezone=?,revision=revision+1 WHERE id=?",
            [name, timezone, id],
        )?;
        self.set_profile(
            id,
            json!({"abbreviation":abbreviation,"stationCode":station}),
        )?;
        Ok(())
    }
    /// Disables the DSP, or enables it again. Nothing acts for a disabled DSP and nobody signs
    /// in to it, so disabling it signs its people out; enabling it runs its schedules from now
    /// on. What it had switched on and connected stays as it was. Either wakes the scheduler and
    /// the live readers, so they stop or start at once. A permanent DSP is never disabled, nor
    /// one being deleted enabled.
    pub fn set_enabled(&self, id: &str, enabled: bool, actor: &str) -> Result<Dsp> {
        let dsp = self.find_dsp(id)?;
        ensure(!dsp.permanent, "permanent_dev_required", 409)?;
        self.ensure_not_deleting(id)?;
        let (from, to, action) = if enabled {
            (DspStatus::Suspended, DspStatus::Active, "dsp.resumed")
        } else {
            (DspStatus::Active, DspStatus::Suspended, "dsp.suspended")
        };
        ensure(dsp.status == from, "dsp_unavailable", 409)?;
        let people = self.dsp(id)?;
        self.across(&people, || {
            self.platform.exec(
                "UPDATE dsps SET status=?,revision=revision+1 WHERE id=?",
                params![to, id],
            )?;
            if enabled {
                self.retime_schedules(id, &dsp.timezone)?;
            } else {
                people.exec("DELETE FROM sessions", [])?;
            }
            self.audit(Some(actor), Some(id), action, "")
        })?;
        self.schedules_moved();
        self.readers_moved();
        self.find_dsp(id)
    }
    /// Whether `profile` can set `id` up: the abbreviation is the DSP's short code, which
    /// names its address, chosen once, and free.
    pub fn ensure_dsp_profile(&self, id: &str, profile: &DspSetupRequest) -> Result<()> {
        match self.find_dsp(id)?.code {
            Some(code) => ensure(
                code.eq_ignore_ascii_case(&profile.abbreviation),
                "short_code_locked",
                409,
            ),
            None => {
                let code = profile.abbreviation.to_ascii_lowercase();
                ensure(short_code(&code), "invalid_short_code", 400)?;
                ensure(self.code_available(&code)?, "short_code_taken", 409)
            }
        }
    }
    /// Keeps the DSP's name and its timezone, retiming its schedules when that changes, and its
    /// station code and its short code when given, each in capitals and digits: the short code
    /// only while it has none, as it then names the DSP's address for good. One not given
    /// stays as it is, unset until it's given. Records nothing in the log, which is its
    /// caller's to say; the DSP's open views expire.
    pub fn keep_dsp_profile(
        &self,
        id: &str,
        name: &str,
        timezone: &str,
        station_code: Option<&str>,
        short_code: Option<&str>,
    ) -> Result<()> {
        ensure(
            !name.trim().is_empty()
                && name.chars().count() <= 100
                && crate::foundation::clock::zone(timezone).is_ok()
                && station_code.is_none_or(|code| {
                    (3..=8).contains(&code.len())
                        && code
                            .bytes()
                            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                }),
            "invalid_input",
            400,
        )?;
        let before = self.find_dsp(id)?;
        match (&before.code, short_code) {
            (Some(code), Some(given)) => {
                ensure(code.eq_ignore_ascii_case(given), "short_code_locked", 409)?;
            }
            (None, Some(given)) => {
                self.set_code(id, given)?;
            }
            (_, None) => {}
        }
        self.platform.exec(
            "UPDATE dsps SET name=?,timezone=?,revision=revision+1 WHERE id=?",
            [name, timezone, id],
        )?;
        if before.timezone != timezone {
            self.retime_schedules(id, timezone)?;
            crate::backups::schedule::retime(&self.platform, id, timezone)?;
        }
        let mut given = serde_json::Map::new();
        if let Some(code) = station_code {
            given.insert("stationCode".into(), json!(code));
        }
        if let Some(code) = short_code {
            given.insert("abbreviation".into(), json!(code.to_ascii_uppercase()));
        }
        if !given.is_empty() {
            self.set_profile(id, Value::Object(given))?;
        }
        Ok(())
    }
    /// Keeps the profile a DSP is set up with, as its onboarding asks for it, every part of it
    /// given, and records it.
    pub fn complete_dsp_profile(
        &self,
        id: &str,
        actor: &str,
        profile: &DspSetupRequest,
    ) -> Result<()> {
        let before = self.find_dsp(id)?;
        self.keep_dsp_profile(
            id,
            &profile.name,
            &profile.timezone,
            Some(&profile.station_code),
            Some(&profile.abbreviation),
        )?;
        self.set_profile(id, json!({"setupRequired": false}))?;
        let changes: Vec<_> = [
            ("name", before.name.as_str(), profile.name.as_str()),
            (
                "timezone",
                before.timezone.as_str(),
                profile.timezone.as_str(),
            ),
        ]
        .into_iter()
        .filter(|(_, before, value)| before != value)
        .map(|(field, before, value)| (field, Some(before.to_owned()), Some(value.to_owned())))
        .collect();
        self.audit_with(
            Some(actor),
            Some(id),
            "dsp.settings_updated",
            "",
            None,
            &changes,
        )?;
        self.audit_with(
            Some(actor),
            Some(id),
            "dsp.profile_completed",
            "",
            None,
            &[
                ("station", None, Some(profile.station_code.clone())),
                ("abbreviation", None, Some(profile.abbreviation.clone())),
            ],
        )
    }
    pub fn members(&self, id: &str) -> Result<Vec<MemberRow>> {
        self.dsp(id)?.query_as(MEMBERS, [id])
    }
    // The owner role is mirrored into the legacy column on every write, so it
    // stays the single count that protects a DSP from losing its last owner.
    pub fn set_role(&self, c: &Context, member: &str, role: Option<&str>) -> Result<()> {
        let dsp = c.dsp.id.as_str();
        let people = self.dsp(dsp)?;
        self.across(&people, || {
            let user: (String,) = people
                .one_as(
                    "SELECT user_id FROM memberships WHERE id=? AND dsp_id=?",
                    [member, dsp],
                )?
                .ok_or_else(|| Error::new("member_not_found", 404))?;
            let user = user.0.as_str();
            let current = self
                .grant(user, dsp)?
                .ok_or_else(|| Error::new("member_not_found", 404))?;
            self.ensure_assignable(c, &self.role(dsp, &current.id)?)?;
            let next = role.map(|id| self.role(dsp, id)).transpose()?;
            if let Some(next) = &next {
                self.ensure_assignable(c, next)?;
            }
            if current.owner && !next.as_ref().is_some_and(|next| next.system) {
                ensure(
                    people.count(OWNER_COUNT, [dsp])? > 1,
                    "last_owner_required",
                    409,
                )?;
            }
            let name: (String,) = people
                .one_as(
                    "SELECT first_name||' '||last_name FROM users WHERE id=?",
                    [user],
                )?
                .ok_or_else(|| Error::new("member_not_found", 404))?;
            if let Some(next) = &next {
                people.exec(
                    "UPDATE memberships SET role=?,role_id=? WHERE id=?",
                    [next.legacy(), &next.id, member],
                )?;
            } else {
                // Removal invalidates links addressed to them, including legacy duplicates,
                // so they cannot rejoin on their own. Invitations they sent stay open.
                people.exec(
                    "DELETE FROM invitations WHERE dsp_id=? AND used_at IS NULL \
                     AND email=(SELECT email FROM users WHERE id=?) COLLATE NOCASE",
                    [dsp, user],
                )?;
                people.exec("DELETE FROM memberships WHERE id=?", [member])?;
            }
            self.audit_ref(
                Some(c.actor()),
                Some(dsp),
                if next.is_some() {
                    "member.role_changed"
                } else {
                    "member.removed"
                },
                next.as_ref().map_or("", |next| &next.name),
                Some(&name.0),
                &[(
                    "role",
                    Some(current.name),
                    next.as_ref().map(|next| next.name.clone()),
                )],
                Some(("member", user)),
            )?;
            if next.is_none() {
                self.delete_account(dsp, user)?;
            }
            self.expire_views(dsp)?;
            Ok(())
        })
    }
    // A removed member's account goes with their membership, freeing the email for a fresh
    // invitation, and their own settings with it. Their name stays on the activity they left.
    fn delete_account(&self, dsp: &str, user: &str) -> Result<()> {
        let people = self.dsp(dsp)?;
        if people.one(REMOVABLE_ACCOUNT, [user])?.is_none() {
            return Ok(());
        }
        people.exec("DELETE FROM sessions WHERE user_id=?", [user])?;
        people.exec("DELETE FROM resets WHERE user_id=?", [user])?;
        settings::forget_member(&people, user)?;
        people.exec("DELETE FROM member_preferences WHERE user_id=?", [user])?;
        // Where a release before kept how they arranged the sidebar.
        people.exec(
            "DELETE FROM settings WHERE key=?",
            [format!("sidebar:{user}")],
        )?;
        // Every invitation must name an existing sender, so the ones they sent go too.
        people.exec("DELETE FROM invitations WHERE created_by=?", [user])?;
        people.exec("DELETE FROM users WHERE id=?", [user])?;
        self.forget_linked_member(dsp, user)?;
        // What a feature keeps of them outside the DSP's own database goes with them.
        let owner = self.feature_owner(dsp)?;
        for forget in registry()
            .features
            .iter()
            .filter(|f| f.belongs_to(owner.as_deref()))
            .filter_map(|f| f.deleting.forget_member)
        {
            forget(self, dsp, user)?;
        }
        Ok(())
    }
}
/// Fails unless the platform lists the DSP, for an operator command run beside the
/// server: it reads the platform's database read-only and changes nothing.
pub fn ensure_listed(config: &Config, id: &str) -> Result<()> {
    let path = config.platform().join("accounts.sqlite");
    ensure(path.is_file(), "platform_not_initialized", 404)?;
    db::private_file(&path, false)?;
    let platform = db::Db(db::read_only(path)?);
    ensure(
        platform
            .one("SELECT id FROM dsps WHERE id=?", [id])?
            .is_some(),
        "dsp_not_found",
        404,
    )
}

#[cfg(test)]
#[path = "../tests/backend/dsps.rs"]
mod tests;
