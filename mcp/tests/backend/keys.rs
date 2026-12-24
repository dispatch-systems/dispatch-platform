use super::*;
use crate::testing;
use dispatch_core::testing::{bootstrapped, platform_owner};
use serde_json::json;

#[test]
fn clients_are_named_without_their_whole_user_agent() {
    assert_eq!(
        client_label("claude-code/2.1.283 (external, cli)"),
        "Claude Code 2.1"
    );
    assert_eq!(
        client_label("codex_cli_rs/0.157.1 (Ubuntu 24.04; x86_64) xterm"),
        "Codex 0.157"
    );
    assert_eq!(client_label("curl/8.5.0"), "curl 8.5");
    assert_eq!(client_label("python-httpx2/2.7.0"), "HTTPX2 2.7");
    assert_eq!(client_label("python-httpx/0.28.1"), "httpx 0.28");
    assert_eq!(client_label("python-requests/2.32.3"), "requests 2.32");
    assert_eq!(client_label("Python-urllib/3.12"), "Python 3.12");
    assert_eq!(client_label("Mozilla/5.0 (X11; Linux x86_64)"), "Browser");
    assert_eq!(client_label("my-agent/1.0-beta"), "my-agent 1");
    assert_eq!(client_label("<script>/1"), "script 1");
    assert_eq!(client_label(""), "Unknown");
}
#[test]
fn expiries_are_a_minute_to_five_years_away_or_90_days_for_a_key_that_changes() {
    assert_eq!(expiry(None, false).unwrap(), None);
    // A time days from now, written with its offset as a client may.
    let after = |days: i64| at(now() + days * 86_400_000).replace('Z', "+00:00");
    let kept = expiry(Some(&after(30)), false).unwrap().unwrap();
    assert!(kept.ends_with('Z') && kept > iso());
    assert!(expiry(Some(&after(-1)), false).is_err());
    assert!(expiry(Some(&after(6 * 366)), false).is_err());
    assert!(expiry(Some("next tuesday"), false).is_err());
    // A key that may change something always ends, within 90 days.
    assert!(expiry(Some(&after(89)), true).unwrap().is_some());
    assert_eq!(expiry(None, true).unwrap_err().code, "changing_key_expiry");
    assert_eq!(
        expiry(Some(&after(91)), true).unwrap_err().code,
        "changing_key_expiry"
    );
    assert_eq!(
        expiry(Some(&after(6 * 366)), true).unwrap_err().code,
        "invalid_expiry"
    );
}

#[test]
fn a_key_gains_change_with_each_tool_it_may_newly_change_with() {
    let tools = |levels: &[(&str, ToolLevel)]| -> BTreeMap<String, ToolLevel> {
        levels.iter().map(|(t, l)| ((*t).to_owned(), *l)).collect()
    };
    let one = tools(&[("a", ToolLevel::Change), ("b", ToolLevel::Read)]);
    assert!(gains_change(&tools(&[]), &one));
    assert!(!gains_change(&one, &one));
    // Fewer rights, or the same ones, gain nothing; another tool that changes does.
    assert!(!gains_change(&one, &tools(&[("a", ToolLevel::Read)])));
    assert!(gains_change(
        &one,
        &tools(&[("a", ToolLevel::Change), ("b", ToolLevel::Change)])
    ));
}

#[test]
fn a_key_an_older_release_stored_as_operator_works_and_lists_as_one_that_reads() {
    testing::install();
    let (_root, db, dsp) = bootstrapped();
    let owner = platform_owner(&db);
    let request = |name: &str| {
        AgentKeyRequest::parse(&json!({"name": name, "allDsps": false, "dsps": [dsp],
            "access": "read", "allTools": true, "tools": {}, "expiresAt": null}))
        .unwrap()
    };
    let made = db.create_agent_key(&owner, &request("Laptop")).unwrap();
    let stored = |access: &str| {
        db.platform
            .count(
                "SELECT count(*) FROM agent_keys WHERE id=? AND access=?",
                [made.key.id.as_str(), access],
            )
            .unwrap()
    };
    // A new key is still written with the level an older release reads.
    assert_eq!(stored("read"), 1);
    db.platform
        .exec(
            "UPDATE agent_keys SET access='operator' WHERE id=?",
            [&made.key.id],
        )
        .unwrap();
    assert_eq!(stored("operator"), 1);

    let caller = db.authenticate_agent(&made.token, "curl 8.5").unwrap();
    let caller = db.revalidate_agent(&caller).unwrap();
    let me = db.agent_whoami(&caller).unwrap();
    assert_eq!(me.key.access, AgentAccess::Read);
    assert_eq!(me.dsps[0].id, dsp);
    let listed = db.agent_keys(&HashMap::new()).unwrap().keys;
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].id.as_str(), listed[0].access),
        (made.key.id.as_str(), AgentAccess::Read)
    );
    let renamed = db
        .update_agent_key(&owner, &made.key.id, &request("Desk"))
        .unwrap();
    assert_eq!(renamed.name, "Desk");
}
