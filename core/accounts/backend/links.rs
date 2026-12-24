//! A platform owner's link to the account they have at one DSP, as one of its people. Inside
//! that DSP what they do is that person's: `Store::context` names them as who is acting there,
//! with the access a platform owner has. Every other DSP knows them as before.
use super::sessions::{admitted, noted};
use super::*;
use crate::{Changes, accounts::api::types::AccountLink};

/// What links a platform owner to an account at a DSP: where it is, and the proof it is theirs.
pub struct LinkProof {
    pub dsp: String,
    pub email: String,
    pub password: String,
    /// What its authenticator app gives now, for an account that has one.
    pub code: Option<String>,
    pub ip: String,
}

impl Store {
    /// `dsp`'s person `member`, whom a link names, while their account is active and still one
    /// of the DSP's. A link to an account that isn't has ended, and goes here, where that is
    /// found: the account coming back is not its platform owner's again without its proof.
    fn linked_person(&self, dsp: &str, member: &str) -> Result<Option<PublicUser>> {
        let people = self.directory(Some(dsp))?;
        let person = match UserRow::find(&people, "id", member)?.filter(UserRow::active) {
            Some(row) if admitted(&people, &row.user, Some(dsp))? => Some(row.user),
            _ => None,
        };
        drop(people);
        if person.is_none() {
            self.forget_linked_member(dsp, member)?;
        }
        Ok(person)
    }
    /// Who the session `a` acts as in `dsp`, where that is not its own account: the person
    /// there a platform owner's account is linked to, while theirs lasts. Nobody for a session
    /// an operator issued, an agent's or one that only reads, which is no person's own.
    pub(super) fn acting_member(&self, a: &Auth, dsp: &str) -> Result<Option<PublicUser>> {
        if !a.user.platform_owner || browser::agent(a) || browser::read_only(a) {
            return Ok(None);
        }
        let member: Option<(String,)> = self.platform.one_as(
            "SELECT member_id FROM account_links WHERE owner_id=? AND dsp_id=?",
            [a.user.id.as_str(), dsp],
        )?;
        match member {
            Some((member,)) => self.linked_person(dsp, &member),
            None => Ok(None),
        }
    }
    /// The platform owner whose link `dsp`'s person `member` is.
    pub(super) fn link_owner(&self, dsp: &str, member: &str) -> Result<Option<String>> {
        let owner: Option<(String,)> = self.platform.one_as(
            "SELECT owner_id FROM account_links WHERE dsp_id=? AND member_id=?",
            [dsp, member],
        )?;
        Ok(owner.map(|(owner,)| owner))
    }
    /// Whether what `asker` asked for at `dsp` still has a platform owner's access: they asked
    /// as its person their account is linked to, and both the link and their account stand.
    pub(crate) fn asked_as_platform_owner(&self, dsp: &str, asker: Asker<'_>) -> Result<bool> {
        let Some(owner) = asker.platform_owner else {
            return Ok(false);
        };
        Ok(self.link_owner(dsp, asker.id)?.as_deref() == Some(owner)
            && self.active_platform_owner(owner)?.is_some())
    }
    /// Where the platform owner `owner` is linked: a DSP and its person.
    fn link_of(&self, owner: &str) -> Result<Option<(String, String)>> {
        self.platform.one_as(
            "SELECT dsp_id,member_id FROM account_links WHERE owner_id=?",
            [owner],
        )
    }
    /// Whether the platform owner `owner` has a link, to an account that still stands.
    fn linked(&self, owner: &str) -> Result<bool> {
        Ok(match self.link_of(owner)? {
            Some((dsp, member)) => self.linked_person(&dsp, &member)?.is_some(),
            None => false,
        })
    }
    /// The link of the platform owner `owner`, as their Settings shows it.
    pub fn account_link(&self, owner: &str) -> Result<Option<AccountLink>> {
        let Some((dsp, member)) = self.link_of(owner)? else {
            return Ok(None);
        };
        let Some(person) = self.linked_person(&dsp, &member)? else {
            return Ok(None);
        };
        let role = self.grant(&member, &dsp)?;
        Ok(Some(AccountLink {
            dsp_name: self.find_dsp(&dsp)?.name,
            dsp_id: dsp,
            name: person.name(),
            email: person.email,
            role: role.map_or_else(String::new, |role| role.name),
        }))
    }
    /// Links the platform owner `a` signs in as to `row`, the account at `dsp` whose password
    /// they gave, once its authenticator app's `code` proves it too, where it has one: a wrong
    /// code counts as one given signing in would. A passkey answers only at its DSP's own
    /// address, so an account with a passkey and no app can't be proved here.
    fn link(&self, a: &Auth, dsp: &str, row: &UserRow, code: Option<&str>) -> Result<()> {
        let people = self.directory(Some(dsp))?;
        let fresh = UserRow::find(&people, "id", &row.user.id)?;
        ensure(
            fresh.is_some_and(|fresh| passwords::same_password_user(&fresh, row))
                && admitted(&people, &row.user, Some(dsp))?,
            "invalid_login",
            403,
        )?;
        drop(people);
        // The account as a session of its own names it, which its second factor answers to.
        let member = Auth {
            user: row.user.clone(),
            hash: String::new(),
            csrf: String::new(),
            raw: String::new(),
            preview: None,
            site: self.invitation_site(dsp)?,
            scope: Some(dsp.to_owned()),
        };
        let (passkeys, authenticator) = self.factor_counts(&member)?;
        if authenticator {
            let code = code.ok_or_else(|| Error::new("authenticator_code_required", 403))?;
            self.take_authenticator_code(&member, code)
                .map_err(|error| {
                    let wrong = Code::InvalidAuthenticatorCode;
                    self.second_factor_refused(&member, "authenticator", wrong, error)
                })?;
        } else {
            ensure(passkeys == 0, "authenticator_required", 409)?;
        }
        self.platform.transaction(|| {
            ensure(
                self.link_of(&a.user.id)?.is_none(),
                "account_already_linked",
                409,
            )?;
            ensure(
                self.link_owner(dsp, &row.user.id)?.is_none(),
                "account_linked_elsewhere",
                409,
            )?;
            self.platform.exec(
                "INSERT INTO account_links(owner_id,dsp_id,member_id,linked_at) VALUES (?,?,?,?)",
                params![a.user.id, dsp, row.user.id, iso()],
            )?;
            let name = row.user.name();
            self.audit_with(
                Some(&a.user.id),
                Some(dsp),
                "account.linked",
                "",
                Some(&name),
                &[],
            )
        })
    }
    /// Ends the link of the platform owner `a` signs in as, if they have one.
    pub fn unlink_account(&self, a: &Auth) -> Result<()> {
        self.platform.transaction(|| {
            let Some((dsp, member)) = self.link_of(&a.user.id)? else {
                return Ok(());
            };
            self.platform.exec(
                "DELETE FROM account_links WHERE owner_id=?",
                [a.user.id.as_str()],
            )?;
            let name = self.actor_name(&dsp, &member)?;
            self.audit_with(
                Some(&a.user.id),
                Some(&dsp),
                "account.unlinked",
                "",
                name.as_deref(),
                &[],
            )
        })
    }
    /// Ends the link to `dsp`'s person `member`, whose account is going.
    pub(crate) fn forget_linked_member(&self, dsp: &str, member: &str) -> Result<()> {
        self.platform.exec(
            "DELETE FROM account_links WHERE dsp_id=? AND member_id=?",
            [dsp, member],
        )?;
        Ok(())
    }
    /// Ends every link to `dsp`'s people, as the DSP is deleted.
    pub(crate) fn forget_links(&self, dsp: &str) -> Result<()> {
        self.platform
            .exec("DELETE FROM account_links WHERE dsp_id=?", [dsp])?;
        Ok(())
    }
}

impl crate::State {
    /// Links the platform owner `auth` signs in as to the account `proof` names at its DSP,
    /// proved theirs as signing in to it would be: by its password, a wrong one counted and
    /// noted as one tried signing in, and by its authenticator app's code where it has one.
    pub async fn link_account(
        self: &std::sync::Arc<Self>,
        auth: Auth,
        proof: LinkProof,
    ) -> Result<()> {
        let LinkProof {
            dsp,
            email,
            password,
            code,
            ip,
        } = proof;
        let (a, at) = (auth.clone(), dsp.clone());
        let row = self
            .write(Changes::Everything, move |db| {
                db.authenticate(&a.raw, &a.site)?;
                ensure(!db.linked(&a.user.id)?, "account_already_linked", 409)?;
                // The DSP as the platform owner opens it: one of this environment, active.
                db.context(&a, &at, crate::tenancy::roles::ACCESS)?;
                if let Err(error) = db.password_attempt(Some(&at), &email, &ip) {
                    if error.is(Code::RateLimited) {
                        noted(db.note_lockout(&email, Some(&at)));
                    }
                    return Err(error);
                }
                let people = db.directory(Some(&at))?;
                Ok(match UserRow::find(&people, "email", &email)? {
                    Some(row) if row.active() && admitted(&people, &row.user, Some(&at))? => {
                        Some(row)
                    }
                    _ => None,
                })
            })
            .await?;
        let Some(row) = row else {
            return Err(Error::new("invalid_login", 403));
        };
        let expected = row.password.clone();
        let valid = self
            .password_work(move || Ok(crypto::check_password(&password, &expected)))
            .await?;
        if !valid {
            let (user, at) = (row.user.clone(), dsp.clone());
            noted(
                self.write(Changes::Everything, move |db| {
                    db.note_wrong_password(&user, Some(&at))
                })
                .await,
            );
            return Err(Error::new("invalid_login", 403));
        }
        // While the password was checked the session may have ended or its verification aged,
        // and the DSP been disabled.
        self.write(Changes::Everything, move |db| {
            let auth = db.authenticate(&auth.raw, &auth.site)?;
            db.ensure_recent(&auth)?;
            db.context(&auth, &dsp, crate::tenancy::roles::ACCESS)?;
            db.link(&auth, &dsp, &row, code.as_deref())
        })
        .await
    }
}

#[cfg(test)]
#[path = "../tests/backend/links.rs"]
mod tests;
