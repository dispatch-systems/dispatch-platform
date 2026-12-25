//! Whether the folder needs sharing again, from the team and who it's shared with; what Google
//! takes back from a member who stops using Documents or links another account, unless another
//! member uses it too, and of a shortcut taken out; and a DSP disabled while it's shared, which
//! Google is asked nothing more for.
use super::*;
use crate::backend::{
    drive, files,
    support::{ACCOUNT, connect, context, disabling, enable, platform},
};
use dispatch_core::{
    Changes, Code,
    accounts::{Account, Auth, api::types::PublicUser},
    foundation::config::Site,
    server::http::route::Dsp,
    testing,
};

fn member(user: &str, email: &str) -> Member {
    Member {
        user: user.into(),
        email: email.into(),
    }
}
fn shared(user: &str, email: &str) -> Person {
    Person {
        user: user.into(),
        linked: None,
        shared: Some((email.into(), format!("share-{user}"))),
        sharing: Sharing::Shared,
        emailed_at: None,
    }
}

// The minute's check asks nothing of Google: it compares the team with who the folder was
// shared with, and only a difference sends Dispatch to Google.
#[test]
fn the_folder_needs_sharing_again_only_when_the_team_changed() {
    let team = [member("dana", "dana@example.com")];
    assert!(changed(&team, &[]), "Dana joined");
    assert!(!changed(&team, &[shared("dana", "Dana@example.com")]));
    assert!(
        changed(&[], &[shared("dana", "dana@example.com")]),
        "Dana left"
    );
    assert!(
        changed(&team, &[shared("dana", "old@example.com")]),
        "Dana's Dispatch email changed"
    );
    let linked = Person {
        linked: Some("dana.r@example.com".into()),
        ..shared("dana", "dana.r@example.com")
    };
    assert!(
        !changed(&team, &[linked]),
        "shared at the account Dana linked"
    );
    let swapped = [shared("riley", "riley@example.com")];
    assert!(changed(&team, &swapped), "someone else in Dana's place");
    // Waiting on a Google account is no change: the hourly check tries again.
    let waiting = Person {
        shared: None,
        sharing: Sharing::NeedsAccount,
        ..shared("dana", "")
    };
    assert!(!changed(&team, &[waiting]));
}

/// Adds `first` at `email` to the DSP as one of its owners, who use Documents: their user ID.
async fn join(state: &Arc<State>, dsp: &str, first: &str, email: &str) -> String {
    let (at, first, email) = (dsp.to_owned(), first.to_owned(), email.to_owned());
    state
        .write(Changes::Everything, move |db| {
            testing::owner_of(db, &at, &email, &first)
        })
        .await
        .unwrap()
}
/// Changes the role of the member `user` to a new one without Use Documents.
async fn leaves_documents(state: &Arc<State>, dsp: &str, user: &str) {
    let (c, at, user) = (context(state, dsp).await, dsp.to_owned(), user.to_owned());
    state
        .write(Changes::Everything, move |db| {
            let role = db.create_role(&c, "Driver", &[])?;
            let member = db.members(&at)?.into_iter().find(|m| m.user_id == user);
            db.set_role(&c, &member.unwrap().id, Some(&role.id))
        })
        .await
        .unwrap();
}
/// Gives the member `user` a new role with Use Documents, when it's called.
async fn returning(state: &Arc<State>, dsp: &str, user: &str) -> impl FnOnce() + Send + 'static {
    let (config, key) = (state.config.clone(), state.key.clone());
    let (c, dsp, user) = (context(state, dsp).await, dsp.to_owned(), user.to_owned());
    move || {
        let db = Store::open(config, key).unwrap();
        let uses = ["documents.use".to_owned()];
        let role = db.create_role(&c, "Dispatcher", &uses).unwrap();
        let members = db.members(&dsp).unwrap();
        let member = members.iter().find(|m| m.user_id == user).unwrap();
        db.set_role(&c, &member.id, Some(&role.id)).unwrap();
    }
}
/// Links the Google account `email` for the member `user`, when it's called.
fn linking(
    state: &Arc<State>,
    dsp: &str,
    user: &str,
    email: &str,
) -> impl FnOnce() + Send + 'static {
    let (config, key) = (state.config.clone(), state.key.clone());
    let (dsp, user, email) = (dsp.to_owned(), user.to_owned(), email.to_owned());
    move || {
        let db = Store::open(config, key).unwrap();
        db.link_documents_google(&dsp, &user, &email).unwrap();
    }
}
/// How the folder is shared with the member `user`, at `email`, as Documents tells them.
async fn mine_of(state: &Arc<State>, dsp: &str, user: &str, email: &str) -> MySharing {
    let auth = Auth {
        account: Account {
            user: PublicUser {
                id: user.into(),
                email: email.into(),
                first_name: "Avery".into(),
                last_name: "Owner".into(),
                platform_owner: false,
            },
            scope: Some(dsp.into()),
            site: Site::Admin,
        },
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
    };
    let at = dsp.to_owned();
    state
        .read(move |db| mine(db, &db.context(&auth, &at, "documents.use")?))
        .await
        .unwrap()
        .unwrap()
}
/// The DSP's main folder.
async fn folder(state: &Arc<State>, dsp: &str) -> String {
    let at = dsp.to_owned();
    let connection = state.read(move |db| db.documents_connection(&at));
    connection.await.unwrap().unwrap().folder_id
}
/// An account of fixture mode's Google that no other test signs in as, so the requests a
/// test counts are its own.
fn own_account() -> String {
    format!(
        "fixture:sharing-{}@example.test",
        dispatch_core::foundation::crypto::token()
            .unwrap()
            .to_ascii_lowercase()
    )
}
/// Who Google says `account`'s file or folder `id` is shared with, beside the account.
fn shared_with(account: &str, id: &str) -> Vec<String> {
    let mut emails: Vec<String> = drive::fixture::fixture(account, |drive| Ok(drive.shares(id)))
        .unwrap()
        .into_iter()
        .filter(|share| share.role != "owner")
        .filter_map(|share| share.email_address)
        .collect();
    emails.sort();
    emails
}
/// Drive's IDs of the shares of `account`'s file or folder `id`, the account's own among them.
fn shares_of(account: &str, id: &str) -> Vec<String> {
    let shares = drive::fixture::fixture(account, |drive| Ok(drive.shares(id))).unwrap();
    shares.into_iter().map(|share| share.id).collect()
}
/// Has `then` happen once Google next shares `id` or takes a share of it back: before
/// Dispatch asks Google for anything more, or with `inside`, while its next request to Google
/// waits to be let through.
fn on_sharing(account: &str, id: &str, inside: bool, then: impl FnOnce() + Send + 'static) {
    if !inside {
        return drive::fixture_on_sharing(id, then);
    }
    let account = account.to_owned();
    drive::fixture_on_sharing(id, move || {
        drive::fixture::fixture(&account, |remote| {
            remote
                .holds
                .insert(remote.requests + 1, Box::pin(async move { then() }));
            Ok(())
        })
        .unwrap();
    });
}

// A member who no longer holds Use Documents loses the folder and the files Dispatch shared
// with them in Google, and a file whose shortcut is taken out of Documents is shared with no
// one Dispatch shared it with.
#[tokio::test]
async fn google_takes_back_the_shares_of_a_member_who_leaves_documents_and_of_a_removed_shortcut() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    join(&state, &dsp, "Avery", "avery@example.test").await;
    let blake = join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    // A Sheet someone else owns, which Documents holds a shortcut to.
    let sheet = drive::fixture_hidden(&account)
        .unwrap()
        .into_iter()
        .find(|item| item.name == drive::SHARED_SHEET)
        .unwrap();
    let owner = crate::backend::grant::capture(&state, &dsp, None)
        .await
        .unwrap();
    let google = crate::backend::access::open_for(&state, &owner, false)
        .await
        .unwrap()
        .google;
    let shortcut = google.shortcut(&account, &sheet, &folder).await.unwrap();
    sync(&state, &dsp).await.unwrap();
    let team = ["avery@example.test", "blake@example.test"];
    assert_eq!(shared_with(&account, &folder), team);
    assert_eq!(shared_with(&account, &sheet.id), team);

    leaves_documents(&state, &dsp, &blake).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery@example.test"]);
    assert_eq!(shared_with(&account, &sheet.id), ["avery@example.test"]);

    // The shortcut taken out of Documents.
    let c = context(&state, &dsp).await;
    files::trash(&state, c, Dsp("documents.use"), shortcut.id, None)
        .await
        .unwrap();
    sync(&state, &dsp).await.unwrap();
    assert!(shared_with(&account, &sheet.id).is_empty());
}

// Disabled while the folder is shared with the team, the DSP's folder is shared with no one
// more, and who Google already shared it with is kept: once enabled, the minute's check finds
// the member still to share with, who was never told they need a Google account.
#[tokio::test]
async fn a_dsp_disabled_between_two_members_shares_shares_the_folder_with_no_one_more() {
    for inside in [false, true] {
        let (_root, state, dsp) = platform();
        let account = own_account();
        crate::backend::support::connect_as(&state, &dsp, &account).await;
        join(&state, &dsp, "Avery", "avery@example.test").await;
        join(&state, &dsp, "Blake", "blake@example.test").await;
        let folder = folder(&state, &dsp).await;
        // Disabled once the folder is shared with Avery, the first of the team.
        on_sharing(&account, &folder, inside, disabling(&state, &dsp));
        let refused = sync(&state, &dsp).await.unwrap_err();
        assert!(refused.is(Code::DspUnavailable));
        assert_eq!(shared_with(&account, &folder), ["avery@example.test"]);
        let at = dsp.clone();
        let people = state
            .read(move |db| db.documents_people(&at))
            .await
            .unwrap();
        let kept: Vec<_> = people
            .iter()
            .map(|person| person.shared.as_ref().map(|(email, _)| &**email))
            .collect();
        assert_eq!(kept, [Some("avery@example.test")]);
        enable(&state, &dsp).await;
        let at = dsp.clone();
        assert!(state.read(move |db| stale(db, &at)).await.unwrap());
        sync(&state, &dsp).await.unwrap();
        assert_eq!(
            shared_with(&account, &folder),
            ["avery@example.test", "blake@example.test"]
        );
    }
}

// Disabled while a file someone else owns is shared with the team, it's shared with no one
// more, and the share Google already made is kept, so Dispatch can take it back.
#[tokio::test]
async fn a_dsp_disabled_between_two_file_shares_shares_the_file_with_no_one_more() {
    let (_root, state, dsp) = platform();
    connect(&state, &dsp).await;
    join(&state, &dsp, "Avery", "avery@example.test").await;
    join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    // A Sheet someone else owns, which Documents holds a shortcut to.
    let sheet = drive::fixture_hidden(ACCOUNT)
        .unwrap()
        .into_iter()
        .find(|item| item.name == drive::SHARED_SHEET)
        .unwrap();
    let owner = crate::backend::grant::capture(&state, &dsp, None)
        .await
        .unwrap();
    let google = crate::backend::access::open_for(&state, &owner, false)
        .await
        .unwrap()
        .google;
    google.shortcut(ACCOUNT, &sheet, &folder).await.unwrap();
    // Disabled once the Sheet is shared with Avery, the first of the team.
    drive::fixture_on_sharing(&sheet.id, disabling(&state, &dsp));
    let refused = sync(&state, &dsp).await.unwrap_err();
    assert!(refused.is(Code::DspUnavailable));
    assert_eq!(shared_with(ACCOUNT, &sheet.id), ["avery@example.test"]);
    let at = dsp.clone();
    let made = state
        .read(move |db| db.documents_shared_files(&at))
        .await
        .unwrap();
    let made: Vec<_> = made
        .iter()
        .map(|shared| (&*shared.file, &*shared.email))
        .collect();
    assert_eq!(made, [(&*sheet.id, "avery@example.test")]);
    enable(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(
        shared_with(ACCOUNT, &sheet.id),
        ["avery@example.test", "blake@example.test"]
    );
}

// Disabled once the folder is taken back from a member's old address, before it's shared at
// the account they linked: once enabled, the minute's check shares it there, and until then
// they're told it's on its way.
#[tokio::test]
async fn a_dsp_disabled_between_a_members_two_addresses_shares_at_the_new_one_once_enabled() {
    for inside in [false, true] {
        let (_root, state, dsp) = platform();
        let account = own_account();
        crate::backend::support::connect_as(&state, &dsp, &account).await;
        let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
        let folder = folder(&state, &dsp).await;
        sync(&state, &dsp).await.unwrap();
        assert_eq!(shared_with(&account, &folder), ["avery@example.test"]);
        linking(&state, &dsp, &avery, "avery.r@example.test")();
        on_sharing(&account, &folder, inside, disabling(&state, &dsp));
        let refused = sync(&state, &dsp).await.unwrap_err();
        assert!(refused.is(Code::DspUnavailable));
        assert!(shared_with(&account, &folder).is_empty());
        enable(&state, &dsp).await;
        let at = dsp.clone();
        assert!(state.read(move |db| stale(db, &at)).await.unwrap());
        let sharing = mine_of(&state, &dsp, &avery, "avery@example.test").await;
        assert_eq!(sharing.state, SharingState::Pending);
        sync(&state, &dsp).await.unwrap();
        assert_eq!(shared_with(&account, &folder), ["avery.r@example.test"]);
        let sharing = mine_of(&state, &dsp, &avery, "avery@example.test").await;
        assert_eq!(sharing.state, SharingState::Shared);
    }
}

// Two members who use one Google account have one share of the folder. The one who linked it no
// longer has it at the address they moved on from, and the other leaving Documents takes it from
// neither: it goes once no member uses it.
#[tokio::test]
async fn a_share_two_members_use_goes_only_with_the_last_of_them() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    let blake = join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    linking(&state, &dsp, &avery, "blake@example.test")();
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["blake@example.test"]);
    leaves_documents(&state, &dsp, &blake).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["blake@example.test"]);
    linking(&state, &dsp, &avery, "avery.r@example.test")();
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery.r@example.test"]);
}

// Two members who each link the account the other had keep both shares as they are: neither
// loses the folder meanwhile, as they would if Google then refused to share it again.
#[tokio::test]
async fn two_members_who_swap_accounts_keep_both_shares() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    let blake = join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    let before = shares_of(&account, &folder);
    assert_eq!(before.len(), 3);
    linking(&state, &dsp, &avery, "blake@example.test")();
    linking(&state, &dsp, &blake, "avery@example.test")();
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shares_of(&account, &folder), before);
    let at = dsp.clone();
    assert!(!state.read(move |db| stale(db, &at)).await.unwrap());
}

// A sync that stops half-way through a member taking over the account another had leaves that
// share with the member who has it now: it goes when they leave, though the sync never ended.
#[tokio::test]
async fn an_account_taken_over_in_a_sync_that_failed_is_still_taken_back() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    let blake = join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    linking(&state, &dsp, &avery, "avery.r@example.test")();
    linking(&state, &dsp, &blake, "avery@example.test")();
    on_sharing(&account, &folder, false, disabling(&state, &dsp));
    let refused = sync(&state, &dsp).await.unwrap_err();
    assert!(refused.is(Code::DspUnavailable));
    enable(&state, &dsp).await;
    leaves_documents(&state, &dsp, &blake).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery.r@example.test"]);
}

// Drive tells one account's share by its ID, and may list it at another address than Dispatch
// shared it at. It stays for the member who uses it at that address when the other leaves.
#[tokio::test]
async fn a_share_listed_at_another_address_stays_for_the_member_who_uses_it() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    let blake = join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    let (at, user) = (dsp.clone(), avery.clone());
    state
        .write(Changes::Everything, move |db| {
            let people = db.documents_people(&at)?;
            let mut person = known(&people, &user).unwrap().clone();
            person.shared.as_mut().unwrap().0 = "avery.old@example.test".into();
            db.save_documents_person(&at, &person)
        })
        .await
        .unwrap();
    linking(&state, &dsp, &blake, "avery@example.test")();
    leaves_documents(&state, &dsp, &avery).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery@example.test"]);
}

// Drive may list a share without its address. It's still the one a member was noted with at the
// address they use, and stays when another who used it leaves.
#[tokio::test]
async fn a_share_listed_without_its_address_stays_for_the_member_noted_with_it() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    linking(&state, &dsp, &avery, "blake@example.test")();
    sync(&state, &dsp).await.unwrap();
    let before = shares_of(&account, &folder);
    assert_eq!(before.len(), 2);
    drive::fixture::fixture(&account, |drive| {
        drive.hide_addresses(&folder);
        Ok(())
    })
    .unwrap();
    leaves_documents(&state, &dsp, &avery).await;
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shares_of(&account, &folder), before);
}

// A member who links their account while the folder is being shared at their Dispatch email
// keeps the account they linked: the minute's check finds it, and moves the folder there.
#[tokio::test]
async fn an_account_linked_while_the_folder_is_shared_outlasts_the_sync() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    let folder = folder(&state, &dsp).await;
    let links = linking(&state, &dsp, &avery, "avery.r@example.test");
    on_sharing(&account, &folder, false, links);
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery@example.test"]);
    let at = dsp.clone();
    assert!(state.read(move |db| stale(db, &at)).await.unwrap());
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["avery.r@example.test"]);
}

// A member given Use Documents back, who links their account while a sync still takes the folder
// from them, keeps the account they linked: the minute's check shares the folder with it.
#[tokio::test]
async fn an_account_linked_by_a_member_who_is_back_outlasts_the_sync_that_took_their_share() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    leaves_documents(&state, &dsp, &avery).await;
    let returns = returning(&state, &dsp, &avery).await;
    let links = linking(&state, &dsp, &avery, "avery.r@example.test");
    on_sharing(&account, &folder, false, move || {
        returns();
        links();
    });
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["blake@example.test"]);
    let at = dsp.clone();
    assert!(state.read(move |db| stale(db, &at)).await.unwrap());
    sync(&state, &dsp).await.unwrap();
    let team = ["avery.r@example.test", "blake@example.test"];
    assert_eq!(shared_with(&account, &folder), team);
}

// A member Google refused who is given Use Documents back while a sync shares with another is
// asked about again within the minute, as anyone new is.
#[tokio::test]
async fn a_member_google_refused_who_is_back_is_still_to_share_with() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.net").await;
    let folder = folder(&state, &dsp).await;
    sync(&state, &dsp).await.unwrap();
    join(&state, &dsp, "Blake", "blake@example.test").await;
    leaves_documents(&state, &dsp, &avery).await;
    let returns = returning(&state, &dsp, &avery).await;
    on_sharing(&account, &folder, false, returns);
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["blake@example.test"]);
    let at = dsp.clone();
    assert!(state.read(move |db| stale(db, &at)).await.unwrap());
}

// A member who uses the Documents account itself has the folder as its owner, which Google takes
// from no one: they leave Documents as anyone does.
#[tokio::test]
async fn a_member_using_the_documents_account_leaves_without_a_share_to_take_back() {
    let (_root, state, dsp) = platform();
    let account = own_account();
    crate::backend::support::connect_as(&state, &dsp, &account).await;
    let avery = join(&state, &dsp, "Avery", "avery@example.test").await;
    join(&state, &dsp, "Blake", "blake@example.test").await;
    let folder = folder(&state, &dsp).await;
    linking(&state, &dsp, &avery, account.trim_start_matches("fixture:"))();
    sync(&state, &dsp).await.unwrap();
    assert_eq!(shared_with(&account, &folder), ["blake@example.test"]);
    leaves_documents(&state, &dsp, &avery).await;
    sync(&state, &dsp).await.unwrap();
    let at = dsp.clone();
    assert!(!state.read(move |db| stale(db, &at)).await.unwrap());
}
