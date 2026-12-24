use dispatch_core::{
    accounts::{Account, Auth, Context, api::types::PublicUser},
    db::{Store, s},
    server::operations,
    testing,
};

/// A preview platform's first DSP, every feature on, and its owner playing.
pub fn ready() -> (tempfile::TempDir, Store, Context) {
    testing::install(&[], &[&crate::FEATURE]);
    let (root, store) = testing::store();
    let bootstrap = operations::bootstrap(
        &store,
        "games@example.test",
        "Glenn",
        "Player",
        "test-password-long",
    )
    .unwrap();
    let auth = Auth {
        account: Account {
            user: serde_json::from_value(bootstrap["owner"].clone()).unwrap(),
            scope: None,
            site: dispatch_core::foundation::config::Site::Admin,
        },
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
    };
    let mut c = store
        .context(&auth, s(&bootstrap["dsp"], "id"), "games.play")
        .unwrap();
    // They play as one of the DSP's people.
    c.acting = PublicUser {
        platform_owner: false,
        ..auth.account.user
    };
    store.set_code(&c.dsp.id, "summit").unwrap();
    c.dsp = store.find_dsp(&c.dsp.id).unwrap();
    (root, store, c)
}
