//! Linking a member's own Google account: starting a sign-in, and finishing it once Google sends
//! the browser back, which shares the main folder with the address Google proved.
use super::{
    google::{self, Google},
    grant,
    storage::DocumentsStore,
    team::{mine, sync_for},
};
use crate::api::types::{GoogleSignIn, MySharing};
use dispatch_core::{
    Changes, Result, State,
    accounts::Context,
    db::Store,
    ensure,
    foundation::{config::Site, crypto},
    server::http::route::Dsp,
};
use std::sync::Arc;

/// A link sign-in's state names the DSP, then says it links a member's own account, and
/// whether they started on Settings' Connections rather than Documents.
const LINK: &str = ".link.";
const FROM_SETTINGS: &str = ".link.settings.";
pub fn is_link(sign_in: &str) -> bool {
    sign_in.contains(LINK)
}
/// Whether Google sends the browser back to Documents: for a member who linked their account
/// from there. Every other sign-in started on Settings' Connections.
pub fn back_to_documents(sign_in: &str) -> bool {
    is_link(sign_in) && !sign_in.contains(FROM_SETTINGS)
}
/// Starts a member's sign-in with Google to link their own account, from Settings'
/// Connections or else from Documents, at the address `site`.
pub fn start_link(
    db: &Store,
    c: &Context,
    site: &Site,
    from_settings: bool,
) -> Result<GoogleSignIn> {
    let google = Google::of(&db.config)?;
    let link = if from_settings { FROM_SETTINGS } else { LINK };
    let named = google::sign_in_of(&c.dsp.id, site);
    let state = format!("{named}{link}{}", crypto::token()?);
    let verifier = crypto::token()?;
    db.start_documents_sign_in(&c.dsp.id, c.actor(), &state, &verifier)?;
    Ok(GoogleSignIn {
        url: google.link_url(&db.config.origin, &state, &verifier),
    })
}
/// Finishes it: keeps the address Google proved, and shares the folder with it.
pub async fn finish_link(
    state: &Arc<State>,
    c: Context,
    access: Dsp,
    sign_in: String,
    code: String,
) -> Result<Option<MySharing>> {
    ensure(is_link(&sign_in), "documents_connect_expired", 409)?;
    let (dsp, actor) = (c.dsp.id.clone(), c.actor().to_owned());
    let verifier = state
        .write(Changes::Everything, move |db| {
            db.finish_documents_sign_in(&dsp, &actor, &sign_in)
        })
        .await?;
    let owner = grant::capture_member(state, c, access, None).await?;
    let google = Google::of(&state.config)?;
    let email = google
        .linked_email(&state.config.origin, &code, &verifier)
        .await?;
    let c = owner
        .run_member(state, move |db, c| {
            db.link_documents_google(&c.dsp.id, c.actor(), &email)?;
            c.audit(db, "documents.linked", &email)?;
            Ok(c)
        })
        .await?;
    sync_for(state, &owner).await?;
    owner.read(state, move |db, _| mine(db, &c)).await
}
