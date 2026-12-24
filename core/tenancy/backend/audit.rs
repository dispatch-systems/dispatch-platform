use crate::{
    Result,
    accounts::api::types::PLATFORM_SUPPORT,
    db::{Store, at, iso, n, now, s},
    manifest::registry,
    tenancy::api::audit::AuditPage,
};
use serde_json::{Value, json};
use std::sync::LazyLock;
const EXPORT_LIMIT: i64 = 50_000;
const VISIT_WINDOW: i64 = 30 * 60 * 1000;
// Activity older than a year is removed by the collector's periodic cleanup.
const AUDIT_RETENTION: i64 = 365 * 24 * 60 * 60 * 1000;
// Managing a DSP from the platform is never part of that DSP's own log.
const PLATFORM_ONLY: [&str; 28] = [
    "account.linked",
    "account.unlinked",
    "dsp.created",
    "dsp.setup_retried",
    "dsp.code_changed",
    "dsp.custom_id_changed",
    "dsp.feature_enabled",
    "dsp.feature_disabled",
    "dsp.feature_hidden",
    "dsp.feature_shown",
    "dsp.feature_beta",
    "dsp.beta_tester_added",
    "dsp.beta_tester_removed",
    "dsp.backup_schedule_changed",
    "dsp.backup_requested",
    "dsp.backup_downloaded",
    "dsp.ai_support_hidden",
    "dsp.ai_support_shown",
    "dsp.removed",
    "dsp.restored",
    "dsp.suspended",
    "dsp.resumed",
    "dsp.deleted",
    "dsp.owner_view_opened",
    "dsp.linked_view_opened",
    "dsp.support_visibility_changed",
    "diagnostics.fixtures_loaded",
    "development.fixtures_loaded",
];
impl Store {
    pub fn audit(
        &self,
        actor: Option<&str>,
        dsp: Option<&str>,
        action: &str,
        detail: &str,
    ) -> Result<()> {
        self.audit_with(actor, dsp, action, detail, None, &[])
    }
    // Names are stored as text so the event still reads after its subject is deleted.
    pub fn audit_with(
        &self,
        actor: Option<&str>,
        dsp: Option<&str>,
        action: &str,
        detail: &str,
        target: Option<&str>,
        changes: &[AuditChange],
    ) -> Result<()> {
        self.audit_ref(actor, dsp, action, detail, target, changes, None)
    }
    // A reference names the record an event is about, so the log can gather
    // everything involving it even after a rename.
    #[allow(clippy::too_many_arguments)]
    pub fn audit_ref(
        &self,
        actor: Option<&str>,
        dsp: Option<&str>,
        action: &str,
        detail: &str,
        target: Option<&str>,
        changes: &[AuditChange],
        reference: Option<(&str, &str)>,
    ) -> Result<()> {
        let data = (target.is_some() || !changes.is_empty() || reference.is_some()).then(|| {
            json!({"target":target,"ref":reference.map(|(kind,id)|json!({"kind":kind,"id":id})),
                "changes":changes.iter().map(|(field,from,to)|json!({"field":field,"from":from,"to":to})).collect::<Vec<_>>()}).to_string()
        });
        let shown = self.shown(actor, dsp, action)?;
        // A platform owner is known by their account; one of a DSP's people by an id only
        // its directory has, with their name kept beside it.
        let member = match (actor, dsp) {
            (Some(actor), _) if self.platform_owner(actor)? => None,
            (Some(actor), Some(dsp)) => Some((actor, self.member_name(dsp, actor)?)),
            (Some(actor), None) => Some((actor, None)),
            (None, _) => None,
        };
        let (actor_id, member_id, name) = match member {
            Some((id, name)) => (None, Some(id), name),
            None => (actor, None, None),
        };
        self.platform.exec(
            "INSERT INTO audit(at,actor_id,member_id,actor_name,dsp_id,action,detail,data,shown) \
             VALUES (?,?,?,?,?,?,?,?,?)",
            rusqlite::params![
                iso(),
                actor_id,
                member_id,
                name,
                dsp,
                action,
                detail,
                data,
                shown.then_some(1)
            ],
        )?;
        Ok(())
    }
    /// Records what someone did to their own account, outside any DSP's log: a platform
    /// owner's under their account, one of a DSP's people's under their id and name.
    pub fn audit_account(
        &self,
        account: &crate::accounts::Account,
        action: &str,
        detail: &str,
    ) -> Result<()> {
        let user = &account.user;
        let (actor_id, member_id, name) = match account.scope {
            None => (Some(user.id.as_str()), None, None),
            Some(_) => (None, Some(user.id.as_str()), Some(user.name())),
        };
        self.platform.exec(
            "INSERT INTO audit(at,actor_id,member_id,actor_name,action,detail) \
             VALUES (?,?,?,?,?,?)",
            rusqlite::params![iso(), actor_id, member_id, name, action, detail],
        )?;
        Ok(())
    }
    /// The name of `dsp`'s person `id`, while their account lasts.
    fn member_name(&self, dsp: &str, id: &str) -> Result<Option<String>> {
        let Ok(people) = self.dsp(dsp) else {
            return Ok(None);
        };
        let name: Option<(String,)> = people.one_as(
            "SELECT first_name||' '||last_name FROM users WHERE id=?",
            [id],
        )?;
        Ok(name.map(|(name,)| name))
    }
    // Decided as the event is written, so a visit made while hidden stays hidden.
    fn shown(&self, actor: Option<&str>, dsp: Option<&str>, action: &str) -> Result<bool> {
        Ok(match (actor, dsp) {
            (Some(actor), Some(dsp)) if !PLATFORM_ONLY.contains(&action) => {
                self.platform_owner(actor)? && self.support_visible(dsp)
            }
            _ => false,
        })
    }
    // Opening a DSP happens on every load; one entry per half hour says as much.
    pub fn audit_visit(&self, actor: &str, dsp: &str, action: &str, detail: &str) -> Result<()> {
        let recent = self.platform.one(
            "SELECT 1 FROM audit WHERE COALESCE(actor_id,member_id)=? AND dsp_id=? AND action=? \
             AND detail=? AND at>=? LIMIT 1",
            rusqlite::params![actor, dsp, action, detail, at(now() - VISIT_WINDOW)],
        )?;
        if recent.is_some() {
            return Ok(());
        }
        self.audit(Some(actor), Some(dsp), action, detail)
    }
    /// `audit_with`, once a half hour for the actor, DSP, action and the record it's about, which
    /// it keeps as a fact of the event (`field`, the record's `id`).
    pub fn audit_once(
        &self,
        actor: Option<&str>,
        dsp: Option<&str>,
        action: &str,
        detail: &str,
        target: Option<&str>,
        (field, id): (&'static str, &str),
    ) -> Result<()> {
        let recent = self.platform.one(
            "SELECT 1 FROM audit a WHERE COALESCE(a.actor_id,a.member_id) IS ? AND a.dsp_id IS ? \
             AND a.action=? AND a.at>=? AND EXISTS (SELECT 1 FROM json_each(a.data,'$.changes') \
             WHERE json_extract(value,'$.field')=? AND json_extract(value,'$.to')=?) LIMIT 1",
            rusqlite::params![actor, dsp, action, at(now() - VISIT_WINDOW), field, id],
        )?;
        if recent.is_some() {
            return Ok(());
        }
        let fact = [(field, None, Some(id.to_owned()))];
        self.audit_with(actor, dsp, action, detail, target, &fact)
    }
    // Taking a copy of everyone's activity is itself recorded, after the copy is
    // read so an export never lists itself.
    pub fn audit_export(&self, actor: &str, query: AuditQuery) -> Result<AuditPage> {
        let page = self.audit_page(&AuditQuery {
            before: 0,
            limit: EXPORT_LIMIT,
            ..query
        })?;
        let rows = page.events.len();
        let scope = if query.within.is_empty() {
            query.dsp
        } else {
            Some(query.within)
        };
        self.audit(Some(actor), scope, "audit.exported", &rows.to_string())?;
        Ok(page)
    }
    pub fn prune_audit(&self) -> Result<usize> {
        self.platform.exec(
            "DELETE FROM audit WHERE at<?",
            [at(now() - AUDIT_RETENTION)],
        )
    }
    /// Deletes the log of a DSP being deleted: what happened there, and what `people`, its
    /// people who are no other DSP's, did to their own accounts, outside any DSP's log. What
    /// happened at another DSP stays, whoever did it.
    pub fn forget_audit(&self, dsp: &str, people: &[String]) -> Result<()> {
        let people = serde_json::to_string(people)?;
        self.platform.exec(
            "DELETE FROM audit WHERE dsp_id=?1 OR (dsp_id IS NULL AND \
             (actor_id IN (SELECT value FROM json_each(?2)) \
             OR member_id IN (SELECT value FROM json_each(?2))))",
            [dsp, people.as_str()],
        )?;
        Ok(())
    }
    /// The people the DSP's log names as removed from it: their accounts went then, and its
    /// log is what still says they were its people.
    pub fn removed_members(&self, dsp: &str) -> Result<Vec<String>> {
        let removed: Vec<(String,)> = self.platform.query_as(
            "SELECT DISTINCT json_extract(data,'$.ref.id') FROM audit WHERE dsp_id=? \
             AND action='member.removed' AND json_extract(data,'$.ref.kind')='member'",
            [dsp],
        )?;
        Ok(removed.into_iter().map(|(id,)| id).collect())
    }
    pub fn platform_owner(&self, user: &str) -> Result<bool> {
        Ok(self
            .platform
            .one(
                "SELECT 1 FROM users WHERE id=? AND platform_owner=1",
                [user],
            )?
            .is_some())
    }
    pub fn support_visible(&self, dsp: &str) -> bool {
        self.profile(dsp)
            .is_ok_and(|profile| profile.support_visible)
    }
    // A DSP's log lists its members' and the system's actions. A platform owner's
    // appear only where the DSP shows Platform support, and never under their name; their
    // visits never do, not even as the person there they are linked to.
    pub fn audit_page(&self, query: &AuditQuery) -> Result<AuditPage> {
        // Inside a DSP a platform owner is only ever "Platform support".
        const SUPPORT: &str = "(?1 IS NOT NULL AND COALESCE(u.platform_owner,0)=1)";
        const FROM: &str = "FROM audit a LEFT JOIN users u ON u.id=a.actor_id LEFT JOIN dsps \
            d ON d.id=a.dsp_id WHERE (?1 IS NULL OR (a.dsp_id=?1 AND (COALESCE(u.platform_owner,0)=0 OR a.shown=1) \
            AND a.action NOT IN ('dsp.owner_view_opened','dsp.linked_view_opened')))";
        let name = format!(
            "CASE WHEN {SUPPORT} THEN '{PLATFORM_SUPPORT}' ELSE COALESCE(u.first_name||' '||u.last_name,a.actor_name,'System') END"
        );
        let actor = format!(
            "CASE WHEN {SUPPORT} THEN 'support' ELSE COALESCE(a.actor_id,a.member_id,CASE WHEN \
                a.actor_name IS NULL THEN 'system' ELSE 'name:'||a.actor_name END) END"
        );
        let areas = areas();
        const FAILED: &str = "a.action LIKE '%.failed'";
        let filters = format!(
            "{FROM} AND (?2='' OR a.at>=?2) AND (?3='' OR {actor}=?3) AND (?4='' OR a.action \
                LIKE ?4 ESCAPE '\\' OR a.detail LIKE ?4 ESCAPE '\\' OR COALESCE(a.data,'') \
                LIKE ?4 ESCAPE '\\' OR {name} LIKE ?4 ESCAPE '\\' OR COALESCE(d.name,'') \
                LIKE ?4 ESCAPE '\\') AND (?5='' OR a.dsp_id=?5) AND ((?6='' AND ?7='') OR \
                (?6<>'' AND json_extract(a.data,'$.ref.kind')||':'||json_extract(a.data,'$.ref.id')=?6) OR \
                (?7<>'' AND json_extract(a.data,'$.target')=?7))"
        );
        let area = format!("(?8='' OR (?8='failures' AND {FAILED}) OR {areas}=?8)");
        let search = if query.q.is_empty() {
            String::new()
        } else {
            format!(
                "%{}%",
                query
                    .q
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_")
            )
        };
        // The page takes all ten, its total the first eight, and the counts by area the first
        // seven, which leave out the area.
        let params = rusqlite::params![
            query.dsp,
            query.from,
            query.actor,
            search,
            query.within,
            query.subject,
            query.named,
            query.area,
            query.before,
            query.limit
        ];
        let mut events = self.platform.all(
            &format!(
                "SELECT a.id,a.at,CASE WHEN {SUPPORT} \
            THEN NULL ELSE COALESCE(a.actor_id,a.member_id) END actorId,{name} actorName,a.dsp_id dspId,d.name \
            dspName,a.action,a.detail,a.data,{areas} area {filters} AND {area} AND (?9=0 OR \
            a.id<?9) ORDER BY a.id DESC LIMIT \
            ?10"
            ),
            params,
        )?;
        for event in &mut events {
            let data = event["data"]
                .as_str()
                .and_then(|data| serde_json::from_str::<Value>(data).ok())
                .unwrap_or(Value::Null);
            event["target"] = data["target"].clone();
            event["ref"] = data["ref"].clone();
            event["changes"] = if data["changes"].is_array() {
                data["changes"].clone()
            } else {
                json!([])
            };
            event.as_object_mut().unwrap().remove("data");
        }
        for feature in registry().features {
            let Some(names) = feature.audit.names else {
                continue;
            };
            if feature.owner.is_none() {
                names(self, &mut events);
                continue;
            }
            let mut owned = Vec::new();
            let mut indexes = Vec::new();
            for (index, event) in events.iter().enumerate() {
                if self.owns_feature(s(event, "dspId"), feature.owner)? {
                    indexes.push(index);
                    owned.push(event.clone());
                }
            }
            if !owned.is_empty() {
                names(self, &mut owned);
                for (index, event) in indexes.into_iter().zip(owned) {
                    events[index] = event;
                }
            }
        }
        let total = self.platform.count(
            &format!("SELECT count(*) {filters} AND {area}"),
            &params[..8],
        )?;
        let mut counts = serde_json::Map::new();
        let mut failures = 0;
        for row in self.platform.all(
            &format!(
                "SELECT {areas} area,count(*) count,sum({FAILED}) failures {filters} GROUP BY 1"
            ),
            &params[..7],
        )? {
            counts.insert(s(&row, "area").to_owned(), json!(n(&row, "count")));
            failures += n(&row, "failures");
        }
        counts.insert("failures".into(), json!(failures));
        let actors = self.platform.all(
            &format!("SELECT DISTINCT {actor} id,{name} name {FROM} ORDER BY 2"),
            rusqlite::params![query.dsp],
        )?;
        // The platform's log spans every DSP, so it can be narrowed to one.
        let dsps = if query.dsp.is_none() {
            self.platform.all("SELECT DISTINCT d.id,d.name FROM audit a JOIN dsps d ON d.id=a.dsp_id ORDER BY d.name", [])?
        } else {
            Vec::new()
        };
        Ok(serde_json::from_value(
            json!({"events":events,"total":total,"counts":counts,"actors":actors,"dsps":dsps}),
        )?)
    }
}
/// Core's areas, each with the SQL condition on `a.action` its own actions meet and what
/// it answers, in the order the log checks them. `?1` is the DSP whose log it is.
const AREAS: &[(&str, &str)] = &[
    (
        "a.action LIKE 'member.%' OR a.action LIKE 'invitation.%'",
        "'team'",
    ),
    ("a.action LIKE 'role.%'", "'roles'"),
    ("a.action LIKE 'collection.%'", "'collections'"),
    ("a.action LIKE 'schedule.%'", "'schedules'"),
    ("a.action LIKE 'connection.%'", "'connections'"),
    (
        "a.action IN ('dsp.view_opened','dsp.owner_view_opened','dsp.linked_view_opened')",
        "CASE WHEN ?1 IS NULL THEN 'access' ELSE 'team' END",
    ),
    (
        "a.action LIKE 'account.%' OR a.action='support.browser_opened'",
        "'access'",
    ),
    (
        "a.action IN ('dsp.created','dsp.setup_retried','dsp.removed','dsp.restored',\
         'dsp.suspended','dsp.resumed','dsp.deleted','dsp.feature_enabled','dsp.feature_disabled',\
         'dsp.feature_hidden','dsp.feature_shown','dsp.feature_beta','dsp.beta_tester_added','dsp.beta_tester_removed',\
         'dsp.backup_schedule_changed','dsp.backup_requested','dsp.backup_downloaded',\
         'dsp.ai_support_hidden','dsp.ai_support_shown')",
        "'dsps'",
    ),
];
/// The area of the log an event is listed and counted under, as SQL: core's areas, each
/// joined by the prefixes the agents' piece and the features declare for it, and settings for
/// everything else.
fn areas() -> &'static str {
    static AREA: LazyLock<String> = LazyLock::new(|| {
        let agents = registry().agents.into_iter().flat_map(|a| a.audit.areas);
        let declared: Vec<_> = agents
            .chain(registry().features.iter().flat_map(|f| f.audit.areas))
            .collect();
        let mut sql = "CASE".to_owned();
        for (condition, then) in AREAS {
            sql.push_str(&format!(" WHEN {condition}"));
            for (prefix, area) in &declared {
                if *then == format!("'{}'", area.as_str()) {
                    sql.push_str(&format!(" OR a.action LIKE '{prefix}%'"));
                }
            }
            sql.push_str(&format!(" THEN {then}"));
        }
        sql + " ELSE 'settings' END"
    });
    &AREA
}
// A changed field with its previous and new value; either side may be absent.
pub type AuditChange = (&'static str, Option<String>, Option<String>);
pub struct AuditQuery<'a> {
    pub dsp: Option<&'a str>,
    pub area: &'a str,
    pub actor: &'a str,
    pub q: &'a str,
    pub from: &'a str,
    pub before: i64,
    pub limit: i64,
    // One DSP within the platform's log.
    pub within: &'a str,
    // Events about one subject: its "kind:id" reference, or the name older events kept.
    pub subject: &'a str,
    pub named: &'a str,
}
impl Default for AuditQuery<'_> {
    fn default() -> Self {
        Self {
            dsp: None,
            area: "",
            actor: "",
            q: "",
            from: "",
            before: 0,
            limit: 50,
            within: "",
            subject: "",
            named: "",
        }
    }
}
