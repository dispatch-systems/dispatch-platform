//! The platform's mail log: what an email was for, and what became of its invitation; and mail
//! for a DSP that isn't active waiting until it is.
use common::{audits, seeded};
use dispatch_core::testing as common;
use dispatch_core::{
    db::{self, now},
    server::mail,
};
use rusqlite::params;

#[test]
fn the_log_follows_an_invitation_and_failed_mail_can_be_retried_or_discarded() {
    common::install(&[], &[]);
    let (_root, db) = seeded();
    let row = |sql: &str| db.platform.one(sql, []).unwrap().unwrap();
    let dsp = row("SELECT id FROM dsps WHERE name='Northline Logistics'");
    let north = dsp["id"].as_str().unwrap();
    // The inviter and the invitation are Northline's own; the platform routes its token.
    let theirs = |sql: &str| db.dsp(north).unwrap().one(sql, []).unwrap().unwrap();
    let sender = theirs("SELECT user_id id FROM memberships WHERE role='member' LIMIT 1");
    let role = theirs("SELECT role_id id FROM memberships WHERE role='member' LIMIT 1");
    let owner = row("SELECT id FROM users WHERE platform_owner=1");
    db.platform
        .exec(
            "INSERT INTO invitation_routes(hash,dsp_id) VALUES ('hash-1',?)",
            [north],
        )
        .unwrap();
    db.dsp(north)
        .unwrap()
        .exec(
            "INSERT INTO invitations(hash,dsp_id,email,role,role_id,expires_at,created_by,used_at) \
             VALUES ('hash-1',?,'new@example.test','member',?,?,?,?)",
            params![
                dsp["id"].as_str(),
                role["id"].as_str(),
                now() + 1000,
                sender["id"].as_str(),
                now()
            ],
        )
        .unwrap();
    for (id, status, kind, hash) in [
        ("mail_sent", "sent", Some("invitation"), Some("hash-1")),
        ("mail_failed", "failed", None, None),
    ] {
        db.platform
            .exec(
                "INSERT INTO outbox(id,encrypted_message,status,attempts,available_at,created_at,\
                 kind,invitation_hash) VALUES (?,'',?,5,?3,?3,?,?)",
                params![id, status, now(), kind, hash],
            )
            .unwrap();
    }
    let actor = owner["id"].as_str().unwrap();
    let log = mail::log(&db).unwrap();
    let sent = log.iter().find(|m| m.id == "mail_sent").unwrap();
    assert_eq!(sent.recipient.as_deref(), Some("new@example.test"));
    assert_eq!(sent.dsp_name.as_deref(), Some("Northline Logistics"));
    assert!(sent.accepted_at.is_some() && sent.invited_by.is_some());
    assert!(!sent.owner && sent.setup_complete.is_none());
    let failed = log.iter().find(|m| m.id == "mail_failed").unwrap();
    assert!(failed.kind.is_none() && failed.recipient.is_none());

    assert_eq!(
        mail::retry(&db, actor, "mail_sent").unwrap_err().code,
        "email_not_failed"
    );
    mail::retry(&db, actor, "mail_failed").unwrap();
    let retried = mail::log(&db).unwrap();
    let retried = retried.iter().find(|m| m.id == "mail_failed").unwrap();
    assert_eq!((retried.status.as_str(), retried.attempts), ("pending", 0));
    assert!(retried.next_attempt_at.is_some());
    assert_eq!(
        mail::discard(&db, actor, "mail_failed").unwrap_err().code,
        "email_not_failed"
    );
    db.platform
        .exec(
            "UPDATE outbox SET status='failed' WHERE id='mail_failed'",
            [],
        )
        .unwrap();
    mail::discard(&db, actor, "mail_failed").unwrap();
    assert!(
        mail::log(&db)
            .unwrap()
            .iter()
            .all(|m| m.id != "mail_failed")
    );
    let recorded: Vec<String> = audits(&db, None)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["action"].as_str().unwrap().to_owned())
        .filter(|action| action.starts_with("mail."))
        .collect();
    assert_eq!(recorded, ["mail.discarded", "mail.retried"]);
}

#[test]
fn a_dsps_mail_waits_unsent_while_it_isnt_active() {
    common::install(&[], &[]);
    let (_root, db) = seeded();
    let (north,): (String,) = db
        .platform
        .one_as("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let (member,): (String,) = db
        .dsp(&north)
        .unwrap()
        .one_as(
            "SELECT id FROM users WHERE email='member@dispatch.test'",
            [],
        )
        .unwrap()
        .unwrap();
    // What Documents wrote Northline's member, as it does once.
    db.platform
        .exec(
            "INSERT INTO outbox(id,encrypted_message,available_at,created_at,kind,user_id,dsp_id) \
             VALUES ('mail_member','',?3,?3,'documents.google_account',?1,?2)",
            params![member, north, now()],
        )
        .unwrap();
    let due = || -> Vec<String> {
        let rows = mail::due(&db, 5).unwrap();
        rows.iter().map(|row| row.id.clone()).collect()
    };
    let status = |status: &str| common::set_dsp_status(&db, &north, status).unwrap();
    assert_eq!(due(), ["mail_member"]);
    // Disabled, or not all restored, it's kept and doesn't go, even picked to before.
    for held in ["suspended", "failed"] {
        status(held);
        assert!(due().is_empty(), "{held}");
        assert!(!mail::sendable(&db, "mail_member").unwrap(), "{held}");
    }
    // Active again, it goes.
    status("active");
    assert_eq!(due(), ["mail_member"]);
    assert!(mail::sendable(&db, "mail_member").unwrap());
}

#[test]
fn mail_that_keeps_failing_is_given_up_on_but_a_notice_of_whats_broken_is_not() {
    common::install(&[], &[]);
    let (_root, db) = seeded();
    let owner = common::platform_owner(&db);
    for kind in ["security", "trouble"] {
        db.platform
            .exec(
                "INSERT INTO outbox(id,encrypted_message,available_at,created_at,kind,user_id) \
                 VALUES (?1,'',0,?2,?1,?3)",
                params![kind, now(), owner],
            )
            .unwrap();
    }
    // Each try of either comes due and fails, as with the server's connection gone.
    let fails = || {
        let tried = mail::due(&db, 5).unwrap();
        for row in &tried {
            mail::record_delivery(&db, row, Some("email_connection_failed")).unwrap();
        }
        tried.len()
    };
    let come_due = "UPDATE outbox SET available_at=0";
    for _ in 0..5 {
        db.platform.exec(come_due, []).unwrap();
        assert_eq!(fails(), 2);
    }
    let failed = now();
    db.platform.exec(come_due, []).unwrap();
    assert_eq!(fails(), 1, "the notice alone");
    let log = mail::log(&db).unwrap();
    let left = |id: &str| log.iter().find(|m| m.id == id).unwrap();
    assert_eq!(left("security").status, "failed");
    let notice = left("trouble");
    assert_eq!((notice.status.as_str(), notice.attempts), ("pending", 6));
    let next = db::millis(notice.next_attempt_at.as_ref().unwrap()).unwrap();
    assert!((16..=17).contains(&((next - failed) / 60_000)));
    // Eight days on, the other is let go.
    let week_old = "UPDATE outbox SET available_at=0,created_at=created_at-?";
    let eight_days = 8 * 24 * 60 * 60 * 1000_i64;
    db.platform.exec(week_old, [eight_days]).unwrap();
    assert_eq!(fails(), 1);
    let left: Vec<String> = mail::log(&db).unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(left, ["trouble"]);
}
