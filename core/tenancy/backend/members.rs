//! A DSP's members: listing them, changing their role, and removing one with their account.
use crate::{
    Error, Result,
    accounts::{Context, api::types::Member},
    db::{FromRow, Row, Store},
    ensure,
    manifest::registry,
    settings,
};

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
