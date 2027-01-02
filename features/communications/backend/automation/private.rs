//! Only a worker that knows how to open a private document may deliver one.
//! Older workers require failed IS NULL. Keep these jobs held for them until
//! the new worker hands them off, as with the queue's audit hold.
use super::{audited, pace};
use dispatch_communications_contract::PRIVATE_DOCUMENT;
use dispatch_core::{Error, Result, db::Store, ensure, foundation::crypto};
use serde_json::json;

pub const PLACEHOLDER: &str = "Private document";

pub(super) fn queued(
    db: &Store,
    dsp: &str,
    automation: &str,
    id: &str,
    body: &str,
    audit: Option<&str>,
) -> Result<(String, Option<&'static str>)> {
    if automation != PRIVATE_DOCUMENT {
        return Ok((body.to_owned(), audit.map(|_| audited::UNCONFIRMED)));
    }
    // Private documents use the caller's transaction. An older audit recovery
    // worker would release the hold without knowing about private delivery.
    ensure(audit.is_none(), "invalid_input", 400)?;
    let sealed = crypto::encrypt(&db.key, &format!("private:{dsp}:{id}"), &json!(body))?;
    let envelope = json!({"parts":pace::parts(body), "sealed":sealed});
    Ok((envelope.to_string(), Some("private_delivery_required")))
}

/// Pace a text before handing it off, without exposing the link to the conversation.
pub(super) fn parts(automation: &str, body: &str) -> Result<usize> {
    if automation != PRIVATE_DOCUMENT {
        return Ok(pace::parts(body));
    }
    let envelope: serde_json::Value = serde_json::from_str(body)?;
    envelope["parts"]
        .as_u64()
        .map(|n| n as usize)
        .ok_or_else(unavailable)
}

pub(crate) fn open(db: &Store, dsp: &str, id: &str, body: &str) -> Result<String> {
    let envelope: serde_json::Value = serde_json::from_str(body)?;
    let sealed = envelope["sealed"].as_str().ok_or_else(unavailable)?;
    let value = crypto::decrypt(&db.key, &format!("private:{dsp}:{id}"), sealed)?;
    value.as_str().map(str::to_owned).ok_or_else(unavailable)
}

fn unavailable() -> Error {
    Error::new("credentials_unavailable", 409)
}
