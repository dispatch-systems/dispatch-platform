use super::*;
use crate::foundation::config::Site;

#[test]
fn an_account_or_dsp_with_notices_waiting_cannot_fill_the_queue_every_account_shares() {
    crate::testing::install(&[], &[]);
    let (_root, mut db) = crate::testing::seeded();
    db.config.mail_mode = "capture".into();
    db.config.security.mail_tenant_pending = 7;
    let north = db.dsp_at("nll").unwrap().unwrap().id;
    db.create_user(
        Some(&north),
        "second@dispatch.test",
        "Sam",
        "Reyes",
        "Dispatch-demo-2026!",
    )
    .unwrap();
    let people = db.dsp(&north).unwrap();
    let user = |email: &str| -> PublicUser {
        let id = people
            .one("SELECT id FROM users WHERE email=?", [email])
            .unwrap()
            .unwrap();
        serde_json::from_value(json!({"id":id["id"],"email":email,"firstName":"",
            "lastName":"","platformOwner":false}))
        .unwrap()
    };
    let (member, second) = (user("member@dispatch.test"), user("second@dispatch.test"));
    let site = Site::Dsp("nll".into());
    let waiting = |user: &PublicUser| {
        db.platform
            .count(
                "SELECT count(*) FROM outbox WHERE status='pending' AND kind='security' \
                 AND user_id=?",
                [&user.id],
            )
            .unwrap()
    };
    // One account changing its factors over and over has at most five notices waiting.
    for _ in 0..NOTICES_PENDING + 3 {
        db.tell(&member, Some(&north), &site, Change::PasswordChanged);
    }
    assert_eq!(waiting(&member), NOTICES_PENDING);
    // Its DSP's accounts together have at most the DSP's share.
    for _ in 0..NOTICES_PENDING {
        db.tell(&second, Some(&north), &site, Change::PasswordChanged);
    }
    assert_eq!(waiting(&second), 7 - NOTICES_PENDING);
}
