//! The lease of a DSP's account with a provider: one browser holds it at a time, and none is
//! taken for a DSP disabled or deleted.
use super::*;

#[test]
fn one_account_is_leased_to_one_browser_at_a_time() -> Result<()> {
    let root = tempfile::tempdir()?;
    let dsp = format!("dsp_{}", "a".repeat(32));
    let paycom = Provider::new("paycom");
    let lease = credential_lease(root.path(), &dsp, paycom)?;
    let refusal = credential_lease(root.path(), &dsp, paycom).unwrap_err();
    assert_eq!(refusal.code, "browser_capacity_busy");
    // A different provider account remains available, while the exact account is held.
    let other = credential_lease(root.path(), &dsp, Provider::new("cortex"))?;
    drop(lease);
    let resumed = credential_lease(root.path(), &dsp, paycom)?;
    drop((resumed, other));
    Ok(())
}

#[tokio::test]
async fn a_browser_starting_as_its_dsp_is_disabled_and_deleted_makes_nothing_of_its_folder() {
    crate::testing::install(&[], &[]);
    let (_root, db) = crate::testing::seeded();
    let (dsp,): (String,) = db
        .platform
        .one_as("SELECT id FROM dsps WHERE name='Northline Logistics'", [])
        .unwrap()
        .unwrap();
    let owner = crate::testing::platform_owner(&db);
    let state = crate::State::new(db.config.clone()).unwrap();
    let paycom = Provider::new("paycom");
    let lease = |dsp: &str| {
        let at = dsp.to_owned();
        state.read(move |db| db.browser_lease(&at, paycom).map(drop))
    };
    // A browser's start found the DSP active, and takes its account's lease only once the DSP
    // is disabled, and again once it's deleted.
    crate::testing::set_dsp_status(&db, &dsp, "suspended").unwrap();
    assert_eq!(lease(&dsp).await.unwrap_err().code, "dsp_unavailable");
    db.delete_dsp(&dsp, "Northline Logistics", &owner).unwrap();
    crate::tenancy::deletion::finish(&state).await;
    assert_eq!(lease(&dsp).await.unwrap_err().code, "dsp_not_found");
    assert!(!db.dsp_folder(&dsp).unwrap().exists());
}
