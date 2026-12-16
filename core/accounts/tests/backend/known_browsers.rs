use super::*;

const KEY: &[u8] = b"a key for the browser marks test";

#[test]
fn a_browser_is_known_only_to_the_accounts_it_signed_in_to() {
    let first = recognize(KEY, Some("dsp_north"), "usr_a", "").unwrap();
    assert!(!first.known);
    // Signed in to again from the same browser, the account knows it; another account, the
    // same account in another directory, or another key doesn't.
    let again = recognize(KEY, Some("dsp_north"), "usr_a", &first.cookie).unwrap();
    assert!(again.known);
    assert!(
        !recognize(KEY, Some("dsp_north"), "usr_b", &first.cookie)
            .unwrap()
            .known
    );
    assert!(!recognize(KEY, None, "usr_a", &first.cookie).unwrap().known);
    assert!(
        !recognize(b"another key", Some("dsp_north"), "usr_a", &first.cookie)
            .unwrap()
            .known
    );
    // A mark copied onto another browser's name isn't that browser's.
    let other = recognize(KEY, Some("dsp_north"), "usr_b", "").unwrap();
    let (_, mark) = first.cookie.split_once('.').unwrap();
    let (name, _) = other.cookie.split_once('.').unwrap();
    let copied = format!("{name}.{mark}");
    assert!(
        !recognize(KEY, Some("dsp_north"), "usr_a", &copied)
            .unwrap()
            .known
    );
    // Nor is a cookie that isn't one: it starts again under a new name.
    let forged = recognize(KEY, Some("dsp_north"), "usr_a", "not.a-cookie").unwrap();
    assert!(!forged.known);
    assert_ne!(forged.cookie.split('.').next(), Some("not"));
}

#[test]
fn a_shared_browser_remembers_its_latest_eight_accounts() {
    let mut cookie = String::new();
    for user in 0..9 {
        cookie = recognize(KEY, None, &format!("usr_{user}"), &cookie)
            .unwrap()
            .cookie;
    }
    // Each sign-in moves its account first, so the earliest one is forgotten.
    assert_eq!(cookie.split('.').count(), 1 + MOST_ACCOUNTS);
    assert!(!recognize(KEY, None, "usr_0", &cookie).unwrap().known);
    let latest = recognize(KEY, None, "usr_8", &cookie).unwrap();
    assert!(latest.known);
    assert_eq!(latest.cookie, cookie);
    assert!(recognize(KEY, None, "usr_1", &cookie).unwrap().known);
}
