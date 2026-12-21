use dispatch_core::{accounts::Auth, db::s, server::operations, testing};
use dispatch_core::{accounts::Context, db::Store};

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
        user: serde_json::from_value(bootstrap["owner"].clone()).unwrap(),
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
        site: dispatch_core::foundation::config::Site::Admin,
        scope: None,
    };
    let mut c = store
        .context(&auth, s(&bootstrap["dsp"], "id"), "games.play")
        .unwrap();
    // They play as one of the DSP's people.
    c.acting.platform_owner = false;
    store.set_code(&c.dsp.id, "summit").unwrap();
    c.dsp = store.find_dsp(&c.dsp.id).unwrap();
    (root, store, c)
}
