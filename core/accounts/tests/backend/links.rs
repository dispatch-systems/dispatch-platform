use super::LinkProof;
use crate::{
    Changes, Result, State,
    accounts::{
        Account, Auth, SessionLifetime, SignIn,
        api::types::{PLATFORM_SUPPORT, PublicUser},
        browser,
    },
    foundation::config::{Mail, Site},
    tenancy::roles,
    testing,
};
use std::sync::Arc;

const PASSWORD: &str = "Dispatch-demo-2026!";

/// The seeded platform, served: its platform owner signed in, Northline with its member, and
/// Summit beside it.
struct Linking {
    _root: tempfile::TempDir,
    state: Arc<State>,
    owner: Auth,
    north: String,
    summit: String,
    member: PublicUser,
}
async fn linking() -> Linking {
    testing::install(&[], &[]);
    let (root, db) = testing::seeded();
    let north = db.dsp_at("nll").unwrap().unwrap().id;
    let summit = db.dsp_at("sum").unwrap().unwrap().id;
    let member = db
        .dsp(&north)
        .unwrap()
        .one_as("SELECT * FROM users WHERE email='member@dispatch.test'", [])
        .unwrap()
        .unwrap();
    let mut config = db.config.clone();
    config.mail = Mail::Capture;
    drop(db);
    let state = State::new(config).unwrap();
    let signed = state
        .login(
            SignIn {
                email: "owner@dispatch.test".into(),
                password: PASSWORD.into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Admin,
        )
        .await
        .unwrap();
    let owner = state
        .read(move |db| db.authenticate(&signed.session, &Site::Admin))
        .await
        .unwrap();
    Linking {
        _root: root,
        state,
        owner,
        north,
        summit,
        member,
    }
}
impl Linking {
    /// Links the platform owner to Northline's member, by the password given.
    async fn link(&self, password: &str) -> Result<()> {
        let proof = LinkProof {
            dsp: self.north.clone(),
            email: self.member.email.clone(),
            password: password.into(),
            code: None,
            ip: "192.0.2.1".into(),
        };
        self.state.link_account(self.owner.clone(), proof).await
    }
    /// The id of who `a` acts as in `dsp`.
    async fn acting(&self, a: &Auth, dsp: &str) -> String {
        let (a, dsp) = (a.clone(), dsp.to_owned());
        self.state
            .read(move |db| Ok(db.context(&a, &dsp, roles::ACCESS)?.acting.id))
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_linked_platform_owner_acts_as_their_account_in_its_dsp_and_as_themselves_elsewhere() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    let (owner, north, member) = (at.owner.clone(), at.north.clone(), at.member.clone());
    at.state
        .write(Changes::Everything, move |db| {
            let c = db.context(&owner, &north, roles::ACCESS)?;
            // The DSP's person, with the access a platform owner has there.
            assert_eq!(c.acting, member);
            assert!(c.owner);
            assert_eq!(c.role, "platform_owner");
            // What they do there is logged as that person's.
            c.audit(db, "role.created", "Loaders")?;
            let logged: (Option<String>, Option<String>, Option<String>) = db
                .platform
                .one_as(
                    "SELECT actor_id,member_id,actor_name FROM audit WHERE action='role.created'",
                    [],
                )?
                .unwrap();
            assert_eq!(logged, (None, Some(member.id.clone()), Some(member.name())));
            let link = db.account_link(&owner.user.id)?.unwrap();
            assert_eq!(
                (link.dsp_name.as_str(), link.email.as_str()),
                ("Northline Logistics", "member@dispatch.test")
            );
            Ok(())
        })
        .await
        .unwrap();
    // Another DSP knows them only as Platform support.
    let (owner, summit) = (at.owner.clone(), at.summit.clone());
    let elsewhere = at
        .state
        .read(move |db| Ok(db.context(&owner, &summit, roles::ACCESS)?.acting))
        .await
        .unwrap();
    assert_eq!(elsewhere.id, at.owner.user.id);
    assert_eq!(elsewhere.name(), PLATFORM_SUPPORT);
    // Looking through one of the DSP's roles, they are still that person.
    let (north, people) = (at.north.clone(), at.north.clone());
    let role: (String,) = at
        .state
        .read(move |db| {
            Ok(db
                .dsp(&people)?
                .one_as("SELECT role_id FROM memberships LIMIT 1", [])?
                .unwrap())
        })
        .await
        .unwrap();
    let through = Auth {
        preview: Some(role.0),
        ..at.owner.clone()
    };
    assert_eq!(at.acting(&through, &north).await, at.member.id);
}

#[tokio::test]
async fn a_session_an_operator_issued_stays_the_platform_owner_in_the_linked_dsp() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    for prefix in [browser::WRITE_PREFIX, browser::PREFIX] {
        let issued = Auth {
            raw: format!("{prefix}token"),
            ..at.owner.clone()
        };
        assert_eq!(at.acting(&issued, &at.north).await, at.owner.user.id);
    }
}

#[tokio::test]
async fn a_wrong_password_links_nothing_and_counts_as_one_tried_signing_in() {
    let at = linking().await;
    let refused = at.link("not-the-password-at-all").await.unwrap_err();
    assert_eq!(
        (refused.code.as_str(), refused.status),
        ("invalid_login", 403)
    );
    assert_eq!(at.acting(&at.owner, &at.north).await, at.owner.user.id);
    let (north, member) = (at.north.clone(), at.member.id.clone());
    let noted = at
        .state
        .read(move |db| {
            assert!(db.link_owner(&north, &member)?.is_none());
            db.platform.count(
                "SELECT count(*) FROM audit WHERE action='account.sign_in_failed' AND member_id=?",
                [member.as_str()],
            )
        })
        .await
        .unwrap();
    assert_eq!(noted, 1);
    // Tries here spend the same count signing in to the account does: past it, both refuse.
    let limit = at
        .state
        .read(|db| Ok(db.config.security.password_account_attempts))
        .await
        .unwrap();
    for _ in 1..limit {
        assert_eq!(
            at.link("still-not-the-password").await.unwrap_err().code,
            "invalid_login"
        );
    }
    assert_eq!(at.link(PASSWORD).await.unwrap_err().code, "rate_limited");
    let signing_in = at
        .state
        .login(
            SignIn {
                email: at.member.email.clone(),
                password: PASSWORD.into(),
                ..Default::default()
            },
            SessionLifetime::Standard,
            Site::Dsp("nll".into()),
        )
        .await;
    assert_eq!(signing_in.err().unwrap().code, "rate_limited");
}

#[tokio::test]
async fn an_account_with_a_passkey_and_no_authenticator_app_is_not_linked() {
    let at = linking().await;
    let (north, member) = (at.north.clone(), at.member.id.clone());
    at.state
        .write(Changes::Everything, move |db| {
            db.dsp(&north)?.exec(
                "INSERT INTO account_passkeys(id,user_id,credential,name,created_at) \
                 VALUES ('key',?,'{}','Laptop',0)",
                [&member],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    // A passkey answers only at its DSP's own address: its password alone proves too little.
    let refused = at.link(PASSWORD).await.unwrap_err();
    assert_eq!(refused.code, "authenticator_required");
    assert_eq!(at.acting(&at.owner, &at.north).await, at.owner.user.id);
}

#[tokio::test]
async fn an_account_is_one_platform_owners_and_a_platform_owner_has_one() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    assert_eq!(
        at.link(PASSWORD).await.unwrap_err().code,
        "account_already_linked"
    );
    let (north, member) = (at.north.clone(), at.member.id.clone());
    at.state
        .write(Changes::Everything, move |db| {
            let other =
                db.create_user(None, "second@dispatch.test", "Second", "Owner", PASSWORD)?;
            db.platform
                .exec("UPDATE users SET platform_owner=1 WHERE id=?", [&other.id])?;
            let other = Auth {
                account: Account {
                    user: PublicUser {
                        platform_owner: true,
                        ..other
                    },
                    scope: None,
                    site: Site::Admin,
                },
                hash: String::new(),
                csrf: String::new(),
                raw: String::new(),
                preview: None,
            };
            let people = db.directory(Some(&north))?;
            let row = super::UserRow::find(&people, "id", &member)?.unwrap();
            drop(people);
            let c = db.context(&other, &north, roles::ACCESS)?;
            let refused = db.link(&c, &row, None).unwrap_err();
            assert_eq!(refused.code, "account_linked_elsewhere");
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn work_done_later_for_a_linked_account_is_allowed_through_its_platform_owner() {
    let at = linking().await;
    let may = |user: &str, dsp: &str| {
        let (user, dsp) = (user.to_owned(), dsp.to_owned());
        at.state
            .read(move |db| db.may(&user, &Site::Admin, &dsp, roles::ACCESS))
    };
    // At the platform's address a DSP's person is nobody, until a platform owner acts as them.
    assert!(!may(&at.member.id, &at.north).await.unwrap());
    assert!(may(&at.owner.user.id, &at.north).await.unwrap());
    at.link(PASSWORD).await.unwrap();
    assert!(may(&at.member.id, &at.north).await.unwrap());
    // There the platform owner is that person now, and no longer themselves; elsewhere they are.
    assert!(!may(&at.owner.user.id, &at.north).await.unwrap());
    assert!(may(&at.owner.user.id, &at.summit).await.unwrap());
    assert!(!may(&at.member.id, &at.summit).await.unwrap());
}

#[tokio::test]
async fn an_invitation_a_linked_platform_owner_sent_stands_on_their_access_while_they_are_linked() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    let (owner, north, member) = (at.owner.clone(), at.north.clone(), at.member.clone());
    at.state
        .write(Changes::Everything, move |db| {
            // To the owner's role, which the member they act as could never invite to.
            let c = db.context(&owner, &north, roles::ACCESS)?;
            let raw = db.invite(&c, "new@dispatch.test", &db.owner_role(&north)?)?;
            let site = db.invitation_site(&north)?;
            assert_eq!(
                db.invitation(&raw, &site)?["email"].as_str(),
                Some("new@dispatch.test")
            );
            // The member signed in to the DSP themselves asks for nothing with that access, and
            // what they sent stands on their own role, linked or not.
            let themselves = Auth {
                account: Account {
                    user: member.clone(),
                    site: Site::Dsp("nll".into()),
                    ..owner.account.clone()
                },
                ..owner.clone()
            };
            let c = db.context(&themselves, &north, roles::ACCESS)?;
            assert_eq!(c.asker().id, member.id);
            assert_eq!(c.asker().platform_owner, None);
            let sender = |owner: Option<&str>| {
                db.dsp(&north)?.exec(
                    "UPDATE invitations SET platform_owner_id=? WHERE email='new@dispatch.test'",
                    [owner],
                )
            };
            sender(None)?;
            let own = db.invitation(&raw, &site).unwrap_err();
            assert_eq!(own.code, "invitation_expired");
            sender(Some(&owner.user.id))?;
            db.invitation(&raw, &site)?;
            db.unlink_account(&owner)?;
            let ended = db.invitation(&raw, &site).unwrap_err();
            assert_eq!(ended.code, "invitation_expired");
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn unlinking_makes_them_the_platform_owner_there_again_and_ends_the_views_opened_before() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    let (owner, north) = (at.owner.clone(), at.north.clone());
    at.state
        .write(Changes::Everything, move |db| {
            let token = db.view_token(&db.context(&owner, &north, roles::ACCESS)?);
            db.unlink_account(&owner)?;
            assert_eq!(
                db.context(&owner, &north, roles::ACCESS)?.acting,
                owner.user.as_support()
            );
            let stale = db.from_view(&owner, &token, roles::ACCESS).err().unwrap();
            assert_eq!(stale.code, "dsp_view_expired");
            assert!(db.account_link(&owner.user.id)?.is_none());
            let logged = db.platform.count(
                "SELECT count(*) FROM audit WHERE action IN ('account.linked','account.unlinked') \
                 AND actor_id=? AND dsp_id=? AND shown IS NULL",
                [owner.user.id.as_str(), north.as_str()],
            )?;
            assert_eq!(logged, 2);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_link_ends_when_its_account_is_removed_or_its_dsp_deleted() {
    let at = linking().await;
    // As the platform owner had the DSP open before linking: themselves, to remove the member.
    let (owner, north) = (at.owner.clone(), at.north.clone());
    let before = at
        .state
        .read(move |db| db.context(&owner, &north, roles::ACCESS))
        .await
        .unwrap();
    at.link(PASSWORD).await.unwrap();
    let (owner, north, member) = (at.owner.clone(), at.north.clone(), at.member.id.clone());
    at.state
        .write(Changes::Everything, move |db| {
            let membership: (String,) = db
                .dsp(&north)?
                .one_as("SELECT id FROM memberships WHERE user_id=?", [&member])?
                .unwrap();
            db.set_role(&before, &membership.0, None)?;
            assert_eq!(db.link_of(&owner.user.id)?, None);
            assert_eq!(
                db.context(&owner, &north, roles::ACCESS)?.acting,
                owner.user.as_support()
            );
            Ok(())
        })
        .await
        .unwrap();

    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    let (owner, north) = (at.owner.user.id.clone(), at.north.clone());
    at.state
        .write(Changes::Everything, move |db| {
            testing::set_dsp_status(db, &north, "suspended")?;
            db.delete_dsp(&north, "Northline Logistics", &owner)?;
            assert_eq!(db.link_of(&owner)?, None);
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn a_link_to_an_account_since_disabled_has_ended_and_does_not_come_back_with_it() {
    let at = linking().await;
    at.link(PASSWORD).await.unwrap();
    let (owner, north, member) = (at.owner.clone(), at.north.clone(), at.member.id.clone());
    at.state
        .write(Changes::Everything, move |db| {
            let status = |to: &str| {
                db.dsp(&north)?.exec(
                    "UPDATE users SET status=? WHERE id=?",
                    [to, member.as_str()],
                )
            };
            status("disabled")?;
            assert_eq!(
                db.context(&owner, &north, roles::ACCESS)?.acting,
                owner.user.as_support()
            );
            status("active")?;
            assert_eq!(
                db.context(&owner, &north, roles::ACCESS)?.acting,
                owner.user.as_support()
            );
            assert!(db.account_link(&owner.user.id)?.is_none());
            Ok(())
        })
        .await
        .unwrap();
    // Theirs again only by its proof, which nothing left over stands in the way of.
    at.link(PASSWORD).await.unwrap();
    assert_eq!(at.acting(&at.owner, &at.north).await, at.member.id);
}

#[tokio::test]
async fn linking_asks_for_a_recent_sign_in_where_it_writes_not_only_where_it_is_asked() {
    let at = linking().await;
    let owner = at.owner.clone();
    at.state
        .write(Changes::Everything, move |db| {
            db.people(&owner)?.exec(
                "UPDATE sessions SET created_at=0 WHERE hash=?",
                [owner.hash.as_str()],
            )
        })
        .await
        .unwrap();
    assert_eq!(at.link(PASSWORD).await.unwrap_err().code, "sign_in_again");
    assert_eq!(at.acting(&at.owner, &at.north).await, at.owner.user.id);
}
