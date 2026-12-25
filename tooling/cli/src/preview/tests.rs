use super::{pages::placed, *};
use crate::Native;
use std::os::unix::process::ExitStatusExt;

#[test]
fn the_server_preview_starts_runs_in_a_session_of_its_own_until_stopped_with_what_it_started() {
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    for args in [
        &["git", "init", "-qb", "main"][..],
        &[
            "git",
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-qm",
            "x",
            "--allow-empty",
        ],
    ] {
        Native.command(args, Some(&root), 30).unwrap();
    }
    let scratch = root.join("scratch");
    let log = root.join("dev-server.log");
    // A server and what it starts, which outlive the command that started them.
    let child = detached(
        Command::new("sh").args(["-c", "echo serving; sleep 30 & wait"]),
        &log,
    )
    .unwrap();
    let pid = child.id() as i32;
    let ended = std::thread::spawn(move || {
        let mut child = child;
        child.wait().unwrap()
    });
    assert_eq!(unsafe { libc::getsid(pid) }, pid, "a session of its own");
    let held = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = held.local_addr().unwrap().port();
    let entry = "0b7a2c1e-5d4f-4e3a-9c8b-7a6f5e4d3c2b";
    keep(&scratch, pid, "127.0.0.1", port, entry, &Native).unwrap();
    assert_eq!(
        server(&scratch, &Native),
        Some(Server {
            pid,
            origin: format!("http://127.0.0.1:{port}")
        })
    );
    // The next server takes the last one's port, unless something else holds it.
    let earlier = started(&scratch).unwrap();
    assert_eq!(earlier.entry, entry);
    assert_eq!(super::port("127.0.0.1", Some(&earlier)), 0);
    drop(held);
    // A process another test is starting can hold a copy of a socket a moment after it
    // closed, the one each look opens too.
    let deadline = Instant::now() + Duration::from_secs(10);
    while super::port("127.0.0.1", Some(&earlier)) != port {
        assert!(
            Instant::now() < deadline,
            "the port it was let go of is taken again"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(super::port("127.0.0.1", None), 0);
    // A process with its pid that started at another time isn't the server.
    let path = scratch.join(SERVER);
    let kept = fs::read_to_string(&path).unwrap();
    let mut other: serde_json::Value = serde_json::from_str(&kept).unwrap();
    other["started"] = "Mon Jan 1 00:00:00 2024".into();
    workspace::write_private(&path, &other.to_string()).unwrap();
    assert_eq!(server(&scratch, &Native), None);
    assert_eq!(stop(&root, &scratch, &Native).unwrap(), None);
    assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "left running");
    workspace::write_private(&path, &kept).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !fs::read_to_string(&log).unwrap().contains("serving") {
        assert!(Instant::now() < deadline, "its output goes to its log");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(stop(&root, &scratch, &Native).unwrap(), Some(pid));
    assert_eq!(ended.join().unwrap().signal(), Some(libc::SIGTERM));
    assert_eq!(
        unsafe { libc::kill(-pid, 0) },
        -1,
        "nothing it started is left"
    );
    assert_eq!(server(&scratch, &Native), None);
    // Its address is kept for the next one.
    assert_eq!(started(&scratch).unwrap().port, port);
}
#[test]
fn a_started_server_that_will_never_be_the_checkouts_ends_the_wait_at_once() {
    let log = Path::new("dev-server.log");
    let look = |running, source_matches| dev::Status {
        running,
        origin: None,
        link: None,
        process: None,
        source: None,
        checkout: dev::Source {
            commit: "commit".into(),
            tree: "tree".into(),
            dirty: false,
            fingerprint: "fingerprint".into(),
        },
        source_matches,
        backend_matches: None,
        reason: None,
    };
    let refusal = |status, waited| awaited(status, waited, log).err().unwrap().to_string();
    // Until it serves, only the time a start takes ends the wait.
    assert!(awaited(None, Duration::ZERO, log).unwrap().is_none());
    assert!(
        awaited(Some(look(false, None)), Duration::ZERO, log)
            .unwrap()
            .is_none()
    );
    assert!(refusal(None, STARTING).contains("didn't start in time"));
    assert!(
        awaited(Some(look(true, Some(true))), STARTING, log)
            .unwrap()
            .is_some()
    );
    // What it recorded as it started stays: other code than the checkout's, or none it could name.
    assert!(refusal(Some(look(true, Some(false))), Duration::ZERO).contains("serves other code"));
    assert!(refusal(Some(look(true, None)), Duration::ZERO).contains("without saying what"));
}
#[test]
fn a_ui_file_shows_the_page_tab_or_settings_section_its_owner_draws_it_on() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let file = |path: &str, text: &str| {
        let file = root.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    };
    let owner = |path: &str, declared: &str| file(&format!("{path}/frontend/feature.ts"), declared);
    owner(
        "features/timecard",
        "routes: [{ id: 'paycom', scope: 'dsp', label: 'Timecard' }]",
    );
    owner(
        "features/team",
        "routes: [{ id: 'team', scope: 'dsp', render: ({ view }) => draw({ view }) }]",
    );
    // Ids outside `routes`, and those of what a route holds, aren't pages.
    owner(
        "core/reports",
        "widgets: [{ id: 'reports.latest', label: 'Latest reports' }],\n\
             routes: [{ id: 'reports', scope: 'platform', tabs: [{ id: 'inbox', scope: 'dsp' }] }]",
    );
    // A section loads its module inline, by a function it names, or as `load`, and is written
    // in the list or imported by name; a file it reaches is its own unless a page reaches it.
    owner(
        "core/collection",
        "const load = () =>\n  Promise.all([import('./index.js'), ...cards()]).then(([m]) => m);\n\
             const loadCollectors = () => import('./collectors/index.js');\n\
             export const feature = {\n  settingsSections: [\n\
               { id: 'collection.connections', load, render: ({ view }) => tab({ view }) },\n\
               { id: 'collection.collectors', load: loadCollectors },\n  ],\n};",
    );
    file(
        "core/collection/frontend/index.ts",
        "import './connections.css';\nexport { ConnectionsTab } from './ConnectionsTab.js';",
    );
    file("core/collection/frontend/ConnectionsTab.tsx", "");
    file("core/collection/frontend/connections.css", "");
    file(
        "core/collection/frontend/collectors/index.ts",
        "export { Schedule } from './Schedule.js';",
    );
    file("core/collection/frontend/collectors/Schedule.tsx", "");
    owner(
        "features/communications",
        "const load = () => import('./index.js');\n\
             const loadQuickReplies = () => import('./replies/QuickRepliesSettings.js');\n\
             export const feature = {\n  routes: [{ id: 'communications', scope: 'dsp', preload: load }],\n\
               settingsSections: [\n\
                 { id: 'communications.alerts', load: () => import('./alerts/Alerts.js') },\n\
                 { id: 'communications.quick_replies', load: loadQuickReplies },\n  ],\n};",
    );
    file(
        "features/communications/frontend/index.ts",
        "export { Page } from './page/Page.js';",
    );
    file(
        "features/communications/frontend/page/Page.tsx",
        "import { QuickReplies } from '../replies/QuickReplies.js';\n\
             import { notices } from '../alerts/notices.js';",
    );
    file(
        "features/communications/frontend/replies/QuickReplies.tsx",
        "import './quick-replies.css';",
    );
    file(
        "features/communications/frontend/replies/quick-replies.css",
        "",
    );
    file(
        "features/communications/frontend/replies/QuickRepliesSettings.tsx",
        "",
    );
    file(
        "features/communications/frontend/alerts/Alerts.tsx",
        "import { notices } from './notices.js';\nimport './alerts.css';",
    );
    file("features/communications/frontend/alerts/alerts.css", "");
    file("features/communications/frontend/alerts/notices.ts", "");
    owner(
        "core/accounts",
        "import { profileSection, securitySection } from './settings/sections.js';\n\
             export const feature = { settingsSections: [profileSection, securitySection] };",
    );
    file(
        "core/accounts/frontend/settings/sections.ts",
        "const loadProfile = () => import('./ProfileBadge.js');\n\
             const loadSecurity = () => import('./SecuritySettings.js');\n\
             export const profileSection: CustomSection = { id: 'accounts.profile', load: loadProfile };\n\
             export const securitySection: CustomSection = { id: 'accounts.security', load: loadSecurity };",
    );
    file("core/accounts/frontend/settings/ProfileBadge.tsx", "");
    file(
        "core/accounts/frontend/settings/SecuritySettings.tsx",
        "import { PasswordPanel } from './PasswordPanel.js';",
    );
    file("core/accounts/frontend/settings/PasswordPanel.tsx", "");
    owner(
        "features/settings",
        "routes: [{ id: 'settings', scope: 'dsp', hostsSettings: true }]",
    );
    owner(
        "core/platform_owner",
        "routes: [{ id: 'dsps', scope: 'platform' }, { id: 'jobs', scope: 'platform' }]",
    );
    let at = |id: &str, platform, tab: Option<&str>| Page {
        id: Some(id.to_owned()),
        platform,
        query: None,
        tab: tab.map(|tab| Tab::Id(tab.to_owned())),
    };
    let section = |id: &str| Page {
        tab: Some(Tab::Section(id.to_owned())),
        ..Page::default()
    };
    for (path, shown) in [
        (
            "features/timecard/frontend/TimecardPage.tsx",
            at("paycom", false, None),
        ),
        (
            "features/timecard/frontend/tabs/employees/EmployeeList.tsx",
            at("paycom", false, Some("employees")),
        ),
        (
            "features/team/frontend/RolesTab.tsx",
            at("team", false, Some("roles")),
        ),
        (
            "core/platform_owner/frontend/jobs/JobsPage.tsx",
            at("jobs", true, None),
        ),
        (
            "core/platform_owner/frontend/shared/Table.tsx",
            at("dsps", true, None),
        ),
        (
            "core/reports/frontend/owner/ReportsPage.tsx",
            at("reports", true, None),
        ),
        (
            "core/collection/frontend/ConnectionsTab.tsx",
            section("collection.connections"),
        ),
        (
            "core/collection/frontend/collectors/Schedule.tsx",
            section("collection.collectors"),
        ),
        (
            "core/collection/frontend/connections.css",
            section("collection.connections"),
        ),
        // An owner with sections and no pages shows its first for a file none reaches.
        (
            "core/collection/frontend/useVerification.ts",
            section("collection.connections"),
        ),
        (
            "features/communications/frontend/replies/QuickRepliesSettings.tsx",
            section("communications.quick_replies"),
        ),
        (
            "features/communications/frontend/alerts/alerts.css",
            section("communications.alerts"),
        ),
        // The page's own, though a section's module is beside it or reaches it too.
        (
            "features/communications/frontend/replies/QuickReplies.tsx",
            at("communications", false, None),
        ),
        (
            "features/communications/frontend/replies/quick-replies.css",
            at("communications", false, None),
        ),
        (
            "features/communications/frontend/alerts/notices.ts",
            at("communications", false, None),
        ),
        (
            "core/accounts/frontend/settings/PasswordPanel.tsx",
            section("accounts.security"),
        ),
        ("core/shell/frontend/styles/tokens.css", Page::default()),
    ] {
        assert_eq!(page(root, path), shown, "{path}");
    }
    assert_eq!(settings_route(root).as_deref(), Some("settings"));
    assert_eq!(Page::named("platform:dsps"), at("dsps", true, None));
    assert_eq!(Page::named("paycom"), at("paycom", false, None));
    assert_eq!(
        Page::named("paycom/meal-breaks"),
        at("paycom", false, Some("meal-breaks"))
    );
    assert_eq!(
        Page::named("platform:reports/inbox"),
        at("reports", true, Some("inbox"))
    );
    // A page asked for a record, on a tab of it: what it asks may hold a slash.
    let asked = Page::named("conduct/notes?writeup=w/1&driver=W5DHNV");
    assert_eq!(
        asked,
        Page {
            query: Some("writeup=w/1&driver=W5DHNV".to_owned()),
            ..at("conduct", false, Some("notes"))
        }
    );
    assert_eq!(
        asked.address(Some("conduct")).as_deref(),
        Some("conduct?writeup=w/1&driver=W5DHNV")
    );
}
#[test]
fn a_settings_section_opens_on_the_page_the_server_puts_it_on() {
    let settings = serde_json::json!({"pages": [{"id": "connections"}], "sections": [
        {"id": "collection.connections", "page": "connections"},
        {"id": "timecard.roster", "page": "timecard"},
    ]});
    assert_eq!(
        placed(&settings, "timecard.roster").as_deref(),
        Some("timecard")
    );
    assert_eq!(placed(&settings, "slack.workspaces"), None);
}
