//! The employee boundary with a real migrated tenant and synthetic invitations.
use super::*;
use crate::{
    ConductTier,
    api::types::WriteupInput,
    backend::{copies, support::ready, writeups::Subject},
};
use dispatch_core::{db::now, foundation::config::Site};

fn draft() -> WriteupInput {
    WriteupInput {
        person: "employee".into(),
        category: "tardies".into(),
        tier: ConductTier::Written,
        final_kind: None,
        suspension: None,
        written_on: "2026-01-01".into(),
        statement: "Arrived late.".into(),
        prior: "Discussed the start time.".into(),
        plan: "Arrive on time.".into(),
        investigation_added: false,
        revision: None,
    }
}
fn person() -> Subject {
    Subject {
        code: "employee".into(),
        name: "Taylor Lane".into(),
    }
}
fn notice(store: &Store, c: &Context) -> String {
    writeups::add(store, c, &person(), &draft(), "2026-01-01").unwrap()
}
fn invite(store: &Store, c: &Context, id: &str, copy: bool) -> Value {
    let value = new_secret().unwrap();
    let db = store.dsp(&c.dsp.id).unwrap();
    db.exec("INSERT INTO conduct_links(writeup_id,digest,secret,revision,copy_only,destination,channel) SELECT id,?,?,revision,?,'selector','Email' FROM conduct_writeups WHERE id=?",
        params![crypto::sha(s(&value,"link")),crypto::encrypt(&store.key,&binding(&c.dsp.id,id),&value).unwrap(),copy,id]).unwrap();
    value
}
fn signed(review: &Value) -> Value {
    json!({"action":"sign","session":review["session"],"typed":"Taylor Lane","strokes":[],
        "comments":"Received.","acknowledged":true,"confirmed":false})
}

#[test]
fn failed_pins_commit_and_the_same_link_works_after_the_lock() {
    let (_root, store, c) = ready();
    let id = notice(&store, &c);
    let link = invite(&store, &c, &id, false);
    assert_eq!(s(&link, "pin").len(), 4);
    let mut wrong = link.clone();
    wrong["pin"] = json!(if link["pin"] == "0000" {
        "0001"
    } else {
        "0000"
    });
    for _ in 0..5 {
        assert!(employee::open(&store, &c.dsp, &wrong).is_err())
    }
    assert!(employee::open(&store, &c.dsp, &link).is_err());
    let db = store.dsp(&c.dsp.id).unwrap();
    assert_eq!(
        db.count("SELECT count(*) FROM conduct_activity", [])
            .unwrap(),
        0
    );
    db.exec("UPDATE conduct_links SET locked_until=?", [now() - 1])
        .unwrap();
    for _ in 0..2 {
        let opened = employee::open(&store, &c.dsp, &link).unwrap();
        assert_eq!(opened["notice"]["statement"], "Arrived late.");
        assert!(opened["notice"].get("id").is_none());
    }
    assert_eq!(
        db.count(
            "SELECT count(*) FROM conduct_activity WHERE action='Viewed'",
            []
        )
        .unwrap(),
        1
    );
    assert!(employee::tenant(&store, &Site::Admin).is_err());
    assert!(employee::tenant(&store, &Site::Dsp("unknown".into())).is_err());
}

#[test]
fn editing_replacing_revoking_and_paper_close_already_open_sessions() {
    let (_root, store, c) = ready();
    for action in [
        "edit",
        "legacy edit",
        "revoke",
        "replace",
        "paper",
        "delete",
    ] {
        let id = notice(&store, &c);
        let link = invite(&store, &c, &id, false);
        let opened = employee::open(&store, &c.dsp, &link).unwrap();
        let db = store.dsp(&c.dsp.id).unwrap();
        match action {
            "edit" => writeups::change(
                &store,
                &c,
                &id,
                &person(),
                &WriteupInput {
                    revision: Some(1),
                    ..draft()
                },
                "2026-01-01",
            )
            .unwrap(),
            "legacy edit" => {
                // A paper-only release advances the revision without calling close.
                db.exec(
                    "UPDATE conduct_writeups SET statement='New notice',revision=revision+1 WHERE id=?",
                    [&id],
                ).unwrap();
                assert_eq!(
                    db.count(
                        "SELECT count(*) FROM conduct_links WHERE writeup_id=?",
                        [&id]
                    )
                    .unwrap(),
                    0,
                    "the manager must not be offered a resend for the old revision"
                );
            }
            "delete" => writeups::delete(&store, &c, &id, 1).unwrap(),
            "paper" => copies::keep(&store, &c, &id, 1, &[0xff, 0xd8, 0xff, 0xdb], None).unwrap(),
            _ => {
                close(&db, &c, &id, action).unwrap();
                if action == "replace" {
                    invite(&store, &c, &id, false);
                }
            }
        }
        assert!(employee::respond(&store, &c.dsp, &signed(&opened)).is_err());
        assert!(employee::open(&store, &c.dsp, &link).is_err());
    }
}

#[test]
fn completion_is_single_use_and_only_the_receipt_or_a_new_read_only_copy_returns_the_pdf() {
    let (_root, store, c) = ready();
    for action in ["typed", "drawn", "refuse"] {
        let id = notice(&store, &c);
        let link = invite(&store, &c, &id, false);
        let review = employee::open(&store, &c.dsp, &link).unwrap();
        let second = employee::open(&store, &c.dsp, &link).unwrap();
        let mut answer = signed(&review);
        answer["acknowledged"] = json!(false);
        assert!(employee::respond(&store, &c.dsp, &answer).is_err());
        if action == "refuse" {
            answer["action"] = json!("refuse");
            answer["typed"] = json!("");
            assert!(employee::respond(&store, &c.dsp, &answer).is_err());
            answer["confirmed"] = json!(true);
        } else {
            answer["acknowledged"] = json!(true);
            if action == "drawn" {
                answer["typed"] = json!("");
                answer["strokes"] = json!([[[300, 101], [0, 0]]]);
                assert!(employee::respond(&store, &c.dsp, &answer).is_err());
                answer["strokes"] = json!([[[1, 25], [20, 50], [120, 20]]]);
            }
        }
        let result = employee::respond(&store, &c.dsp, &answer).unwrap();
        assert_eq!(employee::respond(&store, &c.dsp, &answer).unwrap(), result);
        assert!(employee::respond(&store, &c.dsp, &signed(&second)).is_err());
        assert!(employee::open(&store, &c.dsp, &link).is_err());
        let completed = writeups::read(&store, &c.dsp.id, &id).unwrap();
        assert!(completed.row.electronic);
        assert_eq!(completed.row.signed_on.is_some(), action != "refuse");
        assert_eq!(completed.row.refused_on.is_some(), action == "refuse");
        assert!(copies::keep(&store, &c, &id, 2, &[0xff, 0xd8, 0xff, 0xdb], None).is_err());
        let (mime, bytes) = copies::read(&store, &c.dsp.id, &id).unwrap();
        assert_eq!(mime, "application/pdf");
        assert!(bytes.starts_with(b"%PDF-"));
        // A paper-only release must neither back the PDF up as a photo nor
        // overwrite a refusal or delete the writeup without handling its receipt.
        let db = store.dsp(&c.dsp.id).unwrap();
        assert_eq!(
            db.count(
                "SELECT count(*) FROM conduct_copies WHERE writeup_id=?",
                [&id]
            )
            .unwrap(),
            0
        );
        assert!(
            db.exec(
                "UPDATE conduct_writeups SET statement='Old client',revision=revision+1 WHERE id=?",
                [&id]
            )
            .is_err()
        );
        assert!(
            db.exec("DELETE FROM conduct_writeups WHERE id=?", [&id])
                .is_err()
        );
        drop(db);
        assert_eq!(copies::read(&store, &c.dsp.id, &id).unwrap().1, bytes);
        let get = |receipt: &Value| employee::copy(&store, &c.dsp, &json!({"receipt":receipt}));
        assert!(get(&result["receipt"]).is_ok());
        assert!(get(&review["session"]).is_err());
        let copy = invite(&store, &c, &id, true);
        let read = employee::open(&store, &c.dsp, &copy).unwrap();
        assert!(get(&read["receipt"]).is_ok());
        assert!(read.get("session").is_none());
        assert!(employee::open(&store, &c.dsp, &copy).is_err());
        writeups::delete(&store, &c, &id, 2).unwrap();
        assert!(get(&read["receipt"]).is_err());
    }
}

#[tokio::test]
async fn a_refusal_backs_up_once_and_only_the_electronic_aware_delete_finds_its_file() {
    use crate::backend::{backups, settings::BACKUP, support};
    use dispatch_core::{Changes, settings};
    let (_root, state, c) = support::platform();
    let dsp = c.dsp.id.clone();
    let of = c.clone();
    let (id,size) = state.write(Changes::Everything,move |store| {
        let on = json!({"signed_copies":true});
        settings::save(store,&of.dsp.id,of.actor(),&BACKUP,&on,0,false)?;
        let id = notice(store,&of);
        let link = invite(store,&of,&id,false);
        let review = employee::open(store,&of.dsp,&link)?;
        let refusal = json!({"session":review["session"],"action":"refuse","comments":"Received.","acknowledged":false,"confirmed":true,"typed":"","strokes":[]});
        employee::respond(store,&of.dsp,&refusal)?;
        let (_,pdf)=copies::read(store,&of.dsp.id,&id)?;
        Ok((id,pdf.len()))
    }).await.unwrap();
    backups::back_up(&state, &dsp, 1000).await.unwrap();
    backups::back_up(&state, &dsp, 2000).await.unwrap();
    let files = support::files(&dsp);
    assert_eq!(files.len(), 1);
    assert!(files[0].1.ends_with(".pdf"));
    assert_eq!(files[0].2, size);
    let saved=state.read(move |store| {
        assert_eq!(store.dsp(&c.dsp.id)?.count("SELECT COUNT(*) FROM conduct_backups WHERE writeup_id=? AND saved_id IS NOT NULL",[&id])?,0);
        Ok(backups::saved(store,&c,&id,2)?.unwrap().1)
    }).await.unwrap();
    assert_eq!(saved.len(), 1);
}
