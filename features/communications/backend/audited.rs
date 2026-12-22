//! A platform audit and a DSP queue live in separate SQLite files. Commit the
//! held message first, then its audit and receipt together, then release it.
//! A crash at either boundary leaves a decision the next writer can recover.
use super::{automated, automated_chat};
use dispatch_communications_contract::Request;
use dispatch_core::{
    Result,
    db::{Db, Store, migrations::add_column, now},
    foundation::{crypto, observability},
};
use serde_json::json;

/// Earlier workers skip any request with a failure reason. Until the receipt
/// is confirmed, this is the reason they must refuse delivery on rollback.
pub(super) const UNCONFIRMED: &str = "audit_unconfirmed";

const QUEUES: [&str; 2] = [
    "communications_automated_texts",
    "communications_automated_chat",
];

pub(crate) fn migrate(db: &Db) -> Result<()> {
    for table in QUEUES {
        add_column(db, table, "pending_audit", "TEXT")?;
        db.exec(
            &format!(
                "CREATE INDEX IF NOT EXISTS {table}_pending ON {table}(pending_audit) \
            WHERE pending_audit IS NOT NULL"
            ),
            [],
        )?;
    }
    Ok(())
}

pub(crate) fn forget(db: &Store, dsp: &str) -> Result<()> {
    db.platform.exec(
        "DELETE FROM communications_audit_receipts WHERE dsp_id=?",
        [dsp],
    )?;
    Ok(())
}

pub(super) fn ask(
    db: &Store,
    dsp: &str,
    request: Request<'_>,
    audit: &dyn Fn() -> Result<()>,
) -> Result<()> {
    // A retry must find either a released message or a free queue key.
    if pending(db, dsp)? {
        recover(db, dsp)?;
    }
    let receipt = crypto::id("audit")?;
    let inserted = db.platform.transaction(|| {
        db.dsp(dsp)?.transaction(|| {
            let held = Some(receipt.as_str());
            let inserted = match request {
                Request::Sms(sms) => automated::insert(db, dsp, &sms, now(), held)?,
                Request::Slack(chat) => automated_chat::insert(db, dsp, &chat, now(), held)?,
            };
            if inserted {
                audit()?;
                db.platform.exec(
                    "INSERT INTO communications_audit_receipts(dsp_id,receipt) VALUES (?,?)",
                    [dsp, &receipt],
                )?;
            }
            Ok(inserted)
        })
    })?;
    // Both records are durable now. A failed release is retried by upkeep.
    if inserted && let Err(error) = recover(db, dsp) {
        observability::event(
            "error",
            "communications_release_failed",
            json!({"dspId": dsp, "error": error.code}),
        );
    }
    Ok(())
}

pub(super) fn pending(db: &Store, dsp: &str) -> Result<bool> {
    let queue = db.dsp(dsp)?;
    Ok(queue.one(
        "SELECT 1 FROM communications_automated_texts WHERE pending_audit IS NOT NULL \
         UNION ALL SELECT 1 FROM communications_automated_chat WHERE pending_audit IS NOT NULL LIMIT 1",
        [],
    )?.is_some() || db.platform.one(
        "SELECT 1 FROM communications_audit_receipts WHERE dsp_id=? LIMIT 1", [dsp],
    )?.is_some())
}

/// Take the platform write lock before deciding which held messages lack an
/// audit. Consume receipts only after the queue changes commit. Repeating this
/// after a crash during cleanup leaves already released messages alone.
pub(super) fn recover(db: &Store, dsp: &str) -> Result<()> {
    db.platform.transaction(|| {
        let receipts = db.platform.query_as::<(String,)>(
            "DELETE FROM communications_audit_receipts WHERE dsp_id=? RETURNING receipt",
            [dsp],
        )?;
        let confirmed =
            serde_json::to_string(&receipts.into_iter().map(|(id,)| id).collect::<Vec<_>>())?;
        let queue = db.dsp(dsp)?;
        queue.transaction(|| {
            for table in QUEUES {
                queue.exec(
                    &format!(
                        "UPDATE {table} SET pending_audit=NULL, failed=NULL \
                    WHERE pending_audit IN (SELECT value FROM json_each(?))"
                    ),
                    [&confirmed],
                )?;
                // The DSP committed but the platform did not. Nothing was sent.
                queue.exec(
                    &format!("DELETE FROM {table} WHERE pending_audit IS NOT NULL"),
                    [],
                )?;
            }
            Ok(())
        })
    })
}
