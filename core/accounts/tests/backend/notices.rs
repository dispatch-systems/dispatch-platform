use super::*;
use crate::foundation::config::{Mail, Site};

#[test]
fn an_account_or_dsp_with_notices_waiting_cannot_fill_the_queue_every_account_shares() {
    crate::testing::install(&[], &[]);
    let (_root, mut db) = crate::testing::seeded();
    db.config.mail = Mail::Capture;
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
    let account = |email: &str| -> Account {
        let id = people
            .one("SELECT id FROM users WHERE email=?", [email])
            .unwrap()
            .unwrap();
        let user = serde_json::from_value(json!({"id":id["id"],"email":email,"firstName":"",
            "lastName":"","platformOwner":false}))
        .unwrap();
        Account {
            user,
            scope: Some(north.clone()),
            site: Site::Dsp("nll".into()),
        }
    };
    let (member, second) = (
        account("member@dispatch.test"),
        account("second@dispatch.test"),
    );
    let waiting = |account: &Account| {
        db.platform
            .count(
                "SELECT count(*) FROM outbox WHERE status='pending' AND kind='security' \
                 AND user_id=?",
                [&account.user.id],
            )
            .unwrap()
    };
    // One account changing its factors over and over has at most five notices waiting.
    for _ in 0..8 {
        db.tell(&member, Change::PasswordChanged);
    }
    assert_eq!(waiting(&member), 5);
    // Its DSP's accounts together have at most the DSP's share.
    for _ in 0..5 {
        db.tell(&second, Change::PasswordChanged);
    }
    assert_eq!(waiting(&second), 2);
}
