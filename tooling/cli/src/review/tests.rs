use super::{findings::Tag, *};
use crate::{Native, build::Environment, change::Repository, pr, preview};
use std::{
    process::Command,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use tier::Changed;

#[test]
fn a_change_is_light_standard_or_sensitive_by_the_paths_it_changes() {
    let judge = |paths: &[(&str, usize)]| {
        tier::judge(
            &paths
                .iter()
                .map(|(path, lines)| Changed {
                    path: (*path).to_owned(),
                    lines: *lines,
                })
                .collect::<Vec<_>>(),
        )
    };
    // What commits after a pass need: nothing for documentation, the tests read alone for
    // tests, and a pass for the rest, a test or a README on a sensitive path among it.
    for (paths, needs) in [
        (vec![], tier::Later::Nothing),
        (vec!["README.md"], tier::Later::Nothing),
        (
            vec!["README.md", "features/dvic/tests/api/week.rs"],
            tier::Later::Tests,
        ),
        (
            vec![
                "features/dvic/tests/api/week.rs",
                "features/dvic/api/week.rs",
            ],
            tier::Later::Pass,
        ),
        (vec!["core/accounts/tests/api/mfa.rs"], tier::Later::Pass),
        (vec!["core/accounts/README.md"], tier::Later::Pass),
        (vec!["AGENTS.md"], tier::Later::Pass),
    ] {
        // Whatever their size, which sets a change's tier at its first pass alone.
        let changed: Vec<Changed> = paths
            .iter()
            .map(|path| Changed {
                path: (*path).to_owned(),
                lines: tier::LARGE,
            })
            .collect();
        assert_eq!(tier::later(&changed), needs, "{paths:?}");
    }
    for (path, shown) in [
        (
            "android/relay/src/main/kotlin/com/dspdispatch/relay/ui/SetupScreen.kt",
            true,
        ),
        ("android/relay/src/main/res/values/strings.xml", true),
        (
            "android/relay/src/test/kotlin/com/dspdispatch/relay/ui/SetupTest.kt",
            false,
        ),
        (
            "android/relay/src/main/kotlin/com/dspdispatch/relay/sms/Sender.kt",
            false,
        ),
        (
            "features/communications/tests/frontend/inbox.test.ts",
            false,
        ),
        ("features/communications/frontend/Inbox.test.tsx", false),
    ] {
        assert_eq!(ui(path), shown, "{path}");
    }
    for (paths, tier, reasons) in [
        (
            vec![("README.md", 4), ("features/dvic/tests/api/week.rs", 30)],
            Tier::Light,
            vec![],
        ),
        (
            vec![("features/dvic/frontend/Week.test.ts", 9)],
            Tier::Light,
            vec![],
        ),
        // The support worker's prompts and the review's own rules change behavior.
        (
            vec![("services/support-worker/hermes/skills/x.md", 2)],
            Tier::Standard,
            vec![],
        ),
        (vec![("tooling/review/rules.md", 2)], Tier::Standard, vec![]),
        // In the agent docs' checkout, the skills and AGENTS.md are what agents follow.
        (
            vec![("skills/dispatch-development/references/workflow.md", 4)],
            Tier::Standard,
            vec![],
        ),
        (vec![("AGENTS.md", 1)], Tier::Standard, vec![]),
        (vec![("README.md", 1)], Tier::Light, vec![]),
        // A Rust module's tests.rs is held only under #[cfg(test)].
        (
            vec![("tooling/cli/src/build/tests.rs", 50)],
            Tier::Light,
            vec![],
        ),
        (
            vec![
                ("mcp/backend/toolbox/grants.rs", 3),
                ("core/collection/backend/connections.rs", 3),
                ("ops/scripts/production-reader.py", 3),
            ],
            Tier::Sensitive,
            vec![
                "MCP access",
                "collector credentials",
                "the host manager, releases, updates and backups",
            ],
        ),
        (
            vec![("README.md", 1), ("features/dvic/backend/week.rs", 40)],
            Tier::Standard,
            vec![],
        ),
        (
            vec![
                ("features/dvic/migrations/0004_week.sql", 10),
                ("core/accounts/backend/sessions.rs", 5),
                ("features/dvic/api/routes.rs", 3),
                (".github/workflows/checks.yml", 2),
            ],
            Tier::Sensitive,
            vec![
                "migrations",
                "accounts, sessions and MFA",
                "route access",
                "CI",
            ],
        ),
        // Size alone, not counting lockfiles and generated files.
        (
            vec![
                ("features/dvic/backend/week.rs", 999),
                ("package-lock.json", 5000),
            ],
            Tier::Standard,
            vec![],
        ),
        (
            vec![
                ("features/dvic/backend/week.rs", 600),
                ("features/dvic/frontend/Week.tsx", 400),
            ],
            Tier::Sensitive,
            vec!["1000 changed lines"],
        ),
    ] {
        let judged = judge(&paths);
        assert_eq!(judged.tier, tier, "{paths:?}");
        assert_eq!(judged.reasons, reasons, "{paths:?}");
    }
    assert_eq!(
        tier::numstat("3\t1\ta.rs\0-\t-\tlogo.png\0\n1\t0\tdocs/Review process.md\0")
            .iter()
            .map(|file| (file.path.as_str(), file.lines))
            .collect::<Vec<_>>(),
        [("a.rs", 4), ("logo.png", 0), ("docs/Review process.md", 1)]
    );
}

#[test]
fn findings_are_read_by_tag_and_each_takes_only_its_kind_of_answer() {
    assert_eq!(findings::parse("No findings.\n").unwrap(), (vec![], 0));
    let text = "Two findings.\n\n## Important: a.rs:3 reads another DSP's rows\nThe query has no DSP.\n\
                ## Nit: a.rs:9 one\n## Nit: a.rs:10 two\n## Nit: a.rs:11 three\n## Nit: a.rs:12 four\n\
                ## Pre-existing: b.rs:1 drops the error\n";
    let (found, dropped) = findings::parse(text).unwrap();
    assert_eq!(dropped, 1, "a fourth Nit is past the cap");
    assert_eq!(
        found.iter().map(|finding| finding.tag).collect::<Vec<_>>(),
        [
            Tag::Important,
            Tag::Nit,
            Tag::Nit,
            Tag::Nit,
            Tag::PreExisting
        ]
    );
    for refused in [
        "## Bug: a.rs:1 x\n",
        "## Important:\n",
        "Looks fine to me.\n",
    ] {
        assert!(findings::parse(refused).is_err(), "{refused}");
    }
    let skeleton = findings::skeleton(&found);
    assert!(findings::answers(&found, &skeleton).is_err(), "unanswered");
    let answer = |important: &str, nit: &str| {
        skeleton
            .replacen(
                "reads another DSP's rows\nAnswer:",
                &format!("reads another DSP's rows\nAnswer: {important}"),
                1,
            )
            .replace("one\nAnswer:", &format!("one\nAnswer: {nit}"))
            .replace("two\nAnswer:", "two\nAnswer: fixed")
            .replace("three\nAnswer:", "three\nAnswer: fixed")
            .replace("drops the error\nAnswer:", "drops the error\nAnswer: noted")
    };
    let answered = findings::answers(
        &found,
        &answer("fixed", "declined — it matches the API's name"),
    )
    .unwrap();
    assert_eq!(answered[1].answer, "declined");
    assert_eq!(answered[1].reason, "it matches the API's name");
    for (important, nit) in [
        ("declined it's fine", "fixed"),
        ("wrong", "fixed"),
        ("fixed", "declined"),
    ] {
        assert!(
            findings::answers(&found, &answer(important, nit)).is_err(),
            "{important} / {nit}: a tag's other answers, or one without its reason"
        );
    }
}

#[test]
fn the_review_line_counts_each_tag_by_its_answers_across_passes() {
    let outcome = |tag: &str, answer: &str| Outcome {
        tag: tag.to_owned(),
        what: "a.rs:1 x".to_owned(),
        answer: answer.to_owned(),
        reason: String::new(),
        security: false,
    };
    let passes = [
        Recorded {
            model: "gpt-6.1-sol".to_owned(),
            security_model: Some("gpt-daybreak-blue-latest".to_owned()),
            head: String::new(),
            done: true,
            answers: vec![
                outcome("Important", "fixed"),
                outcome("Nit", "fixed"),
                outcome("Nit", "declined"),
                outcome("Pre-existing", "noted"),
            ],
        },
        Recorded {
            model: "gpt-6.1-sol".to_owned(),
            security_model: None,
            head: String::new(),
            done: true,
            answers: vec![outcome("Question", "kept")],
        },
    ];
    assert_eq!(
        summary(Tier::Sensitive, &passes),
        "Tier sensitive · 2 passes · gpt-6.1-sol, security gpt-daybreak-blue-latest · \
         Important 1 (fixed 1) · Nit 2 (fixed 1, declined 1) · Pre-existing 1 · Question 1 (kept 1)"
    );
    let clean = Recorded {
        model: "gpt-6.1-sol".to_owned(),
        security_model: None,
        answers: vec![],
        head: String::new(),
        done: true,
    };
    assert_eq!(
        summary(Tier::Standard, &[clean]),
        "Tier standard · 1 pass · gpt-6.1-sol · Important 0 · Nit 0 · Pre-existing 0"
    );
}

/// A clone with its own bare origin, its `main` pushed, and the review's templates; its
/// scratch folder goes with it.
struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    scratch: PathBuf,
    github: Github,
}
/// GitHub with the checkout's PR open, as the agent docs' origin, whose PRs nothing checks:
/// `gh` answers from what it was last told, and every other command runs as it is.
#[derive(Default)]
struct Github {
    /// The PR's title and body, once `gh pr edit` wrote them.
    edited: Mutex<Option<(String, String)>>,
    /// Every `gh` command asked of it.
    asked: Mutex<Vec<Vec<String>>>,
    down: AtomicBool,
}
impl Github {
    const PULL: &str = "https://github.com/dispatch-systems/dispatch-agents/pull/7";
    /// The last `gh` command asked of it.
    fn last(&self) -> Vec<String> {
        self.asked.lock().unwrap().last().cloned().unwrap()
    }
}
impl Runner for Github {
    fn command(&self, args: &[&str], cwd: Option<&Path>, timeout: u64) -> Result<Vec<u8>> {
        if args == ["git", "remote", "get-url", "origin"] {
            return Ok(format!("https://github.com/{}.git\n", Repository::AgentDocs.name()).into());
        }
        if args.first() != Some(&"gh") {
            return Native.command(args, cwd, timeout);
        }
        let asked: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let option = |name: &str| {
            let at = asked.iter().position(|arg| arg == name)?;
            asked.get(at + 1).cloned()
        };
        self.asked.lock().unwrap().push(asked.clone());
        require(!self.down.load(Ordering::Relaxed), "GitHub is down.")?;
        let mut edited = self.edited.lock().unwrap();
        Ok(match (args[2], option("--jq")) {
            ("edit", _) => {
                *edited = Some((option("--title").unwrap(), option("--body").unwrap()));
                vec![]
            }
            ("list", Some(_)) => format!("7 {}\n", Self::PULL).into(),
            ("list", None) => {
                let (title, body) = edited.clone().unwrap_or_default();
                let head = Native.command(&["git", "rev-parse", "@{upstream}"], cwd, 30)?;
                serde_json::to_vec(&serde_json::json!([{
                    "number": 7,
                    "url": Self::PULL,
                    "title": title,
                    "body": body,
                    "headRefOid": String::from_utf8(head)?.trim(),
                    "statusCheckRollup": [],
                }]))?
            }
            _ => vec![],
        })
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.scratch);
    }
}
impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = fs::canonicalize(temp.path()).unwrap();
        let origin = base.join("origin.git");
        // Each fixture's own scratch folder: tests run side by side in one process.
        static FIXTURES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let name = format!(
            "review-test-{}-{}",
            std::process::id(),
            FIXTURES.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let root = base.join(&name);
        git(
            &base,
            &[
                "init",
                "-q",
                "--bare",
                "-b",
                "main",
                origin.to_str().unwrap(),
            ],
        );
        git(
            &base,
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                root.to_str().unwrap(),
            ],
        );
        let templates = Path::new(env!("CARGO_MANIFEST_DIR")).join("../review");
        for file in ["brief.md", "security.md", "rules.md"] {
            write(
                &root,
                &format!("tooling/review/{file}"),
                &fs::read_to_string(templates.join(file)).unwrap(),
            );
        }
        write(&root, "features/dvic/backend/week.rs", "fn week() {}\n");
        commit(&root, "base");
        git(&root, &["push", "-q", "-u", "origin", "HEAD:main"]);
        git(&root, &["switch", "-q", "-c", "keep-week"]);
        let scratch = workspace::scratch(&name).unwrap();
        let fixture = Self {
            _temp: temp,
            root,
            scratch,
            github: Github::default(),
        };
        write(
            &fixture.scratch,
            "decisions.md",
            "Keep the week when paging.\n",
        );
        write(
            &fixture.scratch,
            "pr-body.md",
            "# fix(dvic): keep the week when paging\n\n## Summary\n\nPaging keeps the week, not {{rules}}.\n\n\
             ## Symptom\n\nPaging forgot the week.\n\n## Cause\n\nCaused by: unknown\n\n## Fix\n\nx\n\n\
             ## Risk\n\nx\n\n## Verification\n\nx\n\n## Review\n\nNot reviewed: yet\n",
        );
        fixture
    }
    fn prepare(&self, pass: u32) -> Result<()> {
        prepare(
            &self.root,
            &Prepare {
                pass,
                tier: None,
                over_cap: false,
                source: None,
            },
            &Native,
        )
    }
    fn dir(&self, pass: u32) -> PathBuf {
        self.scratch.join("review").join(pass.to_string())
    }
    fn head(&self) -> String {
        Checkout {
            root: &self.root,
            runner: &Native,
        }
        .head()
        .unwrap()
    }
}
fn git(cwd: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap();
    assert!(
        done.status.success(),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
}
fn write(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}
fn commit(root: &Path, message: &str) {
    git(root, &["add", "-A"]);
    git(root, &["commit", "-q", "-m", message]);
}
fn error(result: Result<()>) -> String {
    result.unwrap_err().to_string()
}
/// `record`, in an environment of nothing.
fn record(root: &Path, n: u32, models: &Models, runner: &dyn Runner) -> Result<()> {
    super::record(root, n, models, &Environment::default(), runner)
}

#[test]
fn each_pass_is_pinned_to_the_pushed_head_and_later_ones_read_only_what_changed() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { page() }\n",
    );
    write(
        root,
        "features/dvic/migrations/0004_week.sql",
        "ALTER TABLE x ADD y;\n",
    );
    commit(root, "keep the week");
    assert!(error(fixture.prepare(1)).contains("Push it first"));
    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    write(root, "loose.txt", "x");
    assert!(error(fixture.prepare(1)).contains("Commit the change first"));
    fs::remove_file(root.join("loose.txt")).unwrap();

    fixture.prepare(1).unwrap();
    let first = fixture.head();
    let pass: Pass = read_json(&fixture.dir(1).join("pass.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        (pass.tier, pass.security, pass.head.as_str()),
        (Tier::Sensitive, true, first.as_str())
    );
    assert_eq!(pass.reasons, ["migrations"]);
    let brief = fs::read_to_string(fixture.dir(1).join("brief.md")).unwrap();
    assert!(
        brief.contains(&format!("git diff {}..{first}", pass.base)),
        "{brief}"
    );
    assert!(brief.contains("the whole change"), "{brief}");
    assert!(
        brief.contains("> Paging keeps the week, not {{rules}}."),
        "the change's purpose: {brief}"
    );
    assert!(fixture.dir(1).join("security-brief.md").exists());
    // Its reviewers read a checkout of their own, which the brief sends them to.
    let reading = fs::canonicalize(fixture.dir(1).join("checkout")).unwrap();
    let read = || {
        let checkout = Checkout {
            root: &reading,
            runner: &Native,
        };
        (
            checkout.head().unwrap(),
            fs::read_to_string(reading.join("features/dvic/backend/week.rs")).unwrap(),
        )
    };
    assert_eq!(read(), (first.clone(), "fn week() { page() }\n".to_owned()));
    assert!(
        brief.contains(&format!("checked out for you\nin {}.", reading.display())),
        "{brief}"
    );
    assert!(
        brief.contains(&format!(
            "Hold the change to {}",
            reading.join("tooling/review/rules.md").display()
        )),
        "its rules as that head has them: {brief}"
    );
    // A pass stays pinned to the head its reviewers read, as their checkout does while the
    // worktree moves on, and keeps a lane's results.
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { page(); }\n",
    );
    commit(root, "a later push");
    git(root, &["push", "-q", "origin", "keep-week"]);
    assert!(error(fixture.prepare(1)).contains("is pinned to"));
    assert_eq!(read(), (first.clone(), "fn week() { page() }\n".to_owned()));
    git(root, &["reset", "-q", "--hard", &first]);
    git(root, &["push", "-q", "-f", "origin", "keep-week"]);
    write(&fixture.dir(1), "security-findings.md", "No findings.\n");
    assert!(error(fixture.prepare(1)).contains("reviewed already"));

    assert!(error(take(root, 1, &Native)).contains("findings.md is missing"));
    write(
        &fixture.dir(1),
        "findings.md",
        "## Important: features/dvic/backend/week.rs:1 forgets the DSP\nx\n",
    );
    git(root, &["switch", "-q", "--detach", "HEAD^"]);
    assert!(error(take(root, 1, &Native)).contains("or after it"));
    git(root, &["switch", "-q", "keep-week"]);
    // A fix begun while they read doesn't stop it, and their checkout goes once all answered.
    write(
        root,
        "features/dvic/backend/week.rs",
        "being fixed while they read\n",
    );
    assert!(reading.exists());
    take(root, 1, &Native).unwrap();
    assert!(!reading.exists());
    git(root, &["checkout", "--", "."]);

    let models = Models {
        model: "gpt-6.1-sol",
        security: Some("gpt-daybreak-blue-latest"),
    };
    let recorded = || record(root, 1, &models, &fixture.github);
    assert!(error(recorded()).contains("No answer to"));
    let answers = fixture.dir(1).join("answers.md");
    let text = fs::read_to_string(&answers)
        .unwrap()
        .replace("DSP\nAnswer:", "DSP\nAnswer: fixed");
    fs::write(&answers, text).unwrap();
    assert!(
        error(record(
            root,
            1,
            &Models {
                security: None,
                ..models
            },
            &fixture.github
        ))
        .contains("--security-model")
    );
    assert!(error(recorded()).contains("nothing was committed"));
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week(dsp: Dsp) { page(dsp) }\n",
    );
    commit(root, "keep the DSP");
    // Recording publishes the pass, the fix pushed and the PR's body with its Review line, and
    // keeps no pass it couldn't publish.
    fixture.github.down.store(true, Ordering::Relaxed);
    assert!(error(recorded()).contains("GitHub is down"));
    assert!(!fixture.dir(1).join("record.json").exists());
    fixture.github.down.store(false, Ordering::Relaxed);
    recorded().unwrap();
    let body = fs::read_to_string(fixture.scratch.join("pr-body.md")).unwrap();
    assert!(
        body.ends_with(
            "## Review\n\nTier sensitive · 1 pass · gpt-6.1-sol, security \
             gpt-daybreak-blue-latest · Important 1 (fixed 1) · Nit 0 · Pre-existing 0\n"
        ),
        "{body}"
    );
    let pushed = Checkout {
        root,
        runner: &Native,
    }
    .git(&["rev-parse", "origin/keep-week"])
    .unwrap();
    assert_eq!(pushed, fixture.head());
    let edit = fixture.github.last();
    assert_eq!(edit[..3], ["gh", "pr", "edit"], "{edit:?}");
    assert_eq!(edit.last().unwrap(), pr::titled(&body).1, "{edit:?}");

    // A later pass of a sensitive change has no security review beside it when nothing
    // sensitive changed since and the security review asked for no fix.
    fixture.prepare(2).unwrap();
    let pass: Pass = read_json(&fixture.dir(2).join("pass.json"))
        .unwrap()
        .unwrap();
    assert_eq!(
        (pass.base.as_str(), pass.tier, pass.security),
        (first.as_str(), Tier::Sensitive, false)
    );
    let brief = fs::read_to_string(fixture.dir(2).join("brief.md")).unwrap();
    assert!(brief.contains("what changed since pass 1"), "{brief}");
    assert!(
        brief.contains("don't raise again what they settled"),
        "{brief}"
    );
    assert!(!fixture.dir(2).join("security-brief.md").exists());
    assert!(
        brief.contains(&format!("`git diff {first}..{}`", pass.head)),
        "{brief}"
    );
    assert!(error(fixture.prepare(3)).contains("Answer pass 2 first"));
    assert!(error(fixture.prepare(4)).contains("--over-cap"));
    write(&fixture.dir(2), "findings.md", "No findings.\n");
    assert!(error(fixture.prepare(2)).contains("reviewed already"));
    take(root, 2, &Native).unwrap();
    assert!(error(record(root, 2, &models, &fixture.github)).contains("drop --security-model"));
    let alone = Models {
        security: None,
        ..models
    };
    record(root, 2, &alone, &fixture.github).unwrap();

    // The review stays done through merging main in as git does unaided, but not through a merge
    // edited by hand or a commit after it.
    let unreviewed = || {
        crate::merge::unreviewed(
            root,
            "## Review\n\nTier sensitive\n",
            &fixture.head(),
            &Native,
        )
        .unwrap()
    };
    let main = |path: &str| {
        git(root, &["switch", "-q", "main"]);
        write(root, path, "fn van() {}\n");
        commit(root, path);
        git(root, &["push", "-q", "origin", "main"]);
        git(root, &["switch", "-q", "keep-week"]);
    };
    assert_eq!(unreviewed(), None);
    main("features/vans/backend/van.rs");
    git(root, &["merge", "-q", "--no-edit", "main"]);
    assert_eq!(unreviewed(), None);
    main("features/vans/backend/vans.rs");
    git(root, &["merge", "-q", "--no-commit", "main"]);
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week(dsp: Dsp) { page(&dsp) }\n",
    );
    commit(root, "merge main, and a fix");
    assert!(unreviewed().unwrap().contains("Pass 2 was recorded"));
    // Nor through undoing what main brought, which leaves the branch's files as they were read.
    git(root, &["reset", "-q", "--hard", "HEAD^"]);
    git(root, &["merge", "-q", "--no-edit", "main"]);
    assert_eq!(unreviewed(), None);
    fs::remove_file(root.join("features/vans/backend/vans.rs")).unwrap();
    commit(root, "no second van");
    assert!(unreviewed().unwrap().contains("Pass 2 was recorded"));
    git(root, &["reset", "-q", "--hard", "HEAD^^"]);
    git(root, &["merge", "-q", "--no-commit", "main"]);
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week(dsp: Dsp) { page(&dsp) }\n",
    );
    commit(root, "merge main, and a fix");

    // Once main is merged in, a pass reads the branch's own commits since the last, each with
    // what it changed itself, where the difference between the two heads would show main's
    // changes and hide the undoing of one.
    fs::remove_file(root.join("features/dvic/migrations/0004_week.sql")).unwrap();
    commit(root, "no migration after all");
    git(root, &["push", "-q", "origin", "keep-week"]);
    fixture.prepare(3).unwrap();
    let brief = fs::read_to_string(fixture.dir(3).join("brief.md")).unwrap();
    assert!(
        brief.contains(&format!(
            "`git log --reverse --remerge-diff -p {}..{} ^origin/main`",
            pass.head,
            fixture.head()
        )),
        "{brief}"
    );
    // Without its migration the change is standard, but a later pass reviews no less, and this
    // one reads a migration: its security review is beside it again.
    let pass: Pass = read_json(&fixture.dir(3).join("pass.json"))
        .unwrap()
        .unwrap();
    assert_eq!((pass.tier, pass.security), (Tier::Sensitive, true));
}

#[test]
fn commits_no_answer_accounts_for_get_the_review_their_paths_need() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    let push = || git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    let both = Models {
        model: "gpt-6.1-sol",
        security: Some("gpt-daybreak-blue-latest"),
    };
    let alone = Models {
        security: None,
        ..both
    };
    let pass = |n: u32| -> Pass {
        read_json(&fixture.dir(n).join("pass.json"))
            .unwrap()
            .unwrap()
    };
    let unreviewed = || {
        crate::merge::unreviewed(
            root,
            "## Review\n\nTier sensitive\n",
            &fixture.head(),
            &Native,
        )
        .unwrap()
    };
    write(root, "features/dvic/api/routes.rs", "fn routes() {}\n");
    commit(root, "a route");
    push();
    fixture.prepare(1).unwrap();
    write(&fixture.dir(1), "findings.md", "No findings.\n");
    write(
        &fixture.dir(1),
        "security-findings.md",
        "## Important: features/dvic/api/routes.rs:1 anyone may call it\nx\n",
    );
    take(root, 1, &Native).unwrap();
    let answers = fixture.dir(1).join("security-answers.md");
    let text = fs::read_to_string(&answers)
        .unwrap()
        .replace("call it\nAnswer:", "call it\nAnswer: fixed");
    fs::write(&answers, text).unwrap();
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { member() }\n",
    );
    commit(root, "members alone");
    push();
    record(root, 1, &both, &fixture.github).unwrap();

    // The security review reads the fix it asked for, on a path that isn't sensitive itself.
    fixture.prepare(2).unwrap();
    assert!(pass(2).security);
    write(&fixture.dir(2), "findings.md", "No findings.\n");
    write(&fixture.dir(2), "security-findings.md", "No findings.\n");

    // A test committed since, which no answer accounts for, needs a pass: of the reviewer
    // alone, on the tests alone. Committed before the findings are taken, it doesn't stop that.
    write(
        root,
        "features/dvic/tests/api/week.rs",
        "#[test]\nfn week() {}\n",
    );
    commit(root, "test the week");
    take(root, 2, &Native).unwrap();
    push();
    record(root, 2, &both, &fixture.github).unwrap();
    assert!(unreviewed().unwrap().contains("Pass 2 asks for another"));
    fixture.prepare(3).unwrap();
    assert!(!pass(3).security);
    let brief = fs::read_to_string(fixture.dir(3).join("brief.md")).unwrap();
    assert!(
        brief.contains("the tests changed since pass 2, alone"),
        "{brief}"
    );

    // Documentation and `main` merged in since a pass leave its review done, when it is
    // recorded and after; another test doesn't.
    write(&fixture.dir(3), "findings.md", "No findings.\n");
    take(root, 3, &Native).unwrap();
    git(root, &["switch", "-q", "main"]);
    write(root, "features/vans/backend/van.rs", "fn van() {}\n");
    commit(root, "a van");
    git(root, &["push", "-q", "origin", "main"]);
    git(root, &["switch", "-q", "keep-week"]);
    git(root, &["merge", "-q", "--no-edit", "main"]);
    write(root, "features/dvic/README.md", "# DVIC\n");
    commit(root, "say what it does");
    push();
    record(root, 3, &alone, &fixture.github).unwrap();
    assert_eq!(unreviewed(), None);
    write(root, "features/dvic/README.md", "# DVIC\n\nIts week.\n");
    commit(root, "say more");
    assert_eq!(unreviewed(), None);
    write(
        root,
        "features/dvic/tests/api/week.rs",
        "#[test]\nfn week() { assert!(true) }\n",
    );
    commit(root, "test less");
    assert!(unreviewed().unwrap().contains("review prepare --pass 4"));
}

#[test]
fn a_merge_of_more_than_two_parents_gets_a_pass_of_the_whole_change() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { page() }\n",
    );
    commit(root, "keep the week");
    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    fixture.prepare(1).unwrap();
    write(&fixture.dir(1), "findings.md", "No findings.\n");
    take(root, 1, &Native).unwrap();
    let alone = Models {
        model: "gpt-6.1-sol",
        security: None,
    };
    record(root, 1, &alone, &fixture.github).unwrap();

    // Git shows nothing of what such a merge holds of its own, here a fix beside `main` and a
    // branch of notes: nothing can be told from the commits, nor from what differs since the
    // pass, which would hide the undoing of something `main` brought.
    git(root, &["switch", "-q", "-c", "notes", "HEAD^"]);
    write(root, "features/dvic/README.md", "# DVIC\n");
    commit(root, "notes");
    git(root, &["switch", "-q", "main"]);
    write(root, "features/vans/backend/van.rs", "fn van() {}\n");
    commit(root, "a van");
    git(root, &["push", "-q", "origin", "main"]);
    git(root, &["switch", "-q", "keep-week"]);
    git(root, &["merge", "-q", "--no-commit", "main", "notes"]);
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week(dsp: Dsp) { page(dsp) }\n",
    );
    commit(root, "merge main and the notes, and a fix");
    let needs = crate::merge::unreviewed(
        root,
        "## Review\n\nTier standard\n",
        &fixture.head(),
        &Native,
    );
    assert!(needs.unwrap().unwrap().contains("Pass 1 was recorded"));
    git(root, &["push", "-q", "origin", "keep-week"]);
    fixture.prepare(2).unwrap();
    let brief = fs::read_to_string(fixture.dir(2).join("brief.md")).unwrap();
    let main = Checkout {
        root,
        runner: &Native,
    }
    .git(&["rev-parse", "origin/main"])
    .unwrap();
    assert!(brief.contains("the whole change again"), "{brief}");
    assert!(
        brief.contains(&format!("`git diff {main}..{}`", fixture.head())),
        "{brief}"
    );
}

#[test]
fn a_change_of_documentation_and_tests_alone_needs_no_review_unless_asked() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    write(
        root,
        "features/dvic/tests/api/week.rs",
        "#[test] fn week() {}\n",
    );
    write(root, "features/dvic/README.md", "The week.\n");
    commit(root, "test the week");
    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    // A PR opened before its review is pending, and merging isn't done until it's recorded.
    let pending = crate::merge::unreviewed(
        root,
        "## Review\n\nUnder review\n",
        &fixture.head(),
        &Native,
    )
    .unwrap()
    .unwrap();
    assert!(pending.contains("isn't reviewed"), "{pending}");
    fixture.prepare(1).unwrap();
    assert!(!fixture.dir(1).exists());
    let asked = Prepare {
        pass: 1,
        tier: Some("standard"),
        over_cap: false,
        source: None,
    };
    prepare(root, &asked, &Native).unwrap();
    write(&fixture.dir(1), "findings.md", "No findings.\n");
    take(root, 1, &Native).unwrap();
    let models = Models {
        model: "gpt-6.1-sol",
        security: None,
    };
    // A clean pass recorded after later commits is kept, and the pass after it reviews them,
    // at the tier asked for.
    write(
        root,
        "features/dvic/tests/api/week.rs",
        "#[test] fn weeks() {}\n",
    );
    commit(root, "unreviewed");
    git(root, &["push", "-q", "origin", "keep-week"]);
    let reviewed: Pass = read_json(&fixture.dir(1).join("pass.json"))
        .unwrap()
        .unwrap();
    record(root, 1, &models, &fixture.github).unwrap();
    fixture.prepare(2).unwrap();
    let pass: Pass = read_json(&fixture.dir(2).join("pass.json"))
        .unwrap()
        .unwrap();
    assert_eq!((pass.tier, pass.asked), (Tier::Standard, true));
    assert_eq!(pass.base, reviewed.head);
}

#[test]
fn a_change_to_what_a_page_shows_is_held_to_what_the_user_approved() {
    use preview::Approval;
    let fixture = Fixture::new();
    let root = &fixture.root;
    let approval = || preview::approval(root, &Native).unwrap();
    // A template the scaffolder makes pages from isn't what a page shows.
    write(
        root,
        "tooling/scaffold/templates/feature/frontend/Page.tsx.tmpl",
        "x\n",
    );
    commit(root, "a template");
    assert_eq!(approval(), Approval::None);
    write(
        root,
        "features/dvic/frontend/Week.tsx",
        "export const week = 1;\n",
    );
    commit(root, "the week's page");
    assert_eq!(approval(), Approval::Missing);
    // Approved as the worktree showed it, before it was committed.
    write(
        root,
        "features/dvic/frontend/Week.tsx",
        "export const week = 2;\n",
    );
    write(root, "features/dvic/frontend/week.css", ".week {}\n");
    preview::approve(root, None, &Native).unwrap();
    commit(root, "as shown");
    assert_eq!(approval(), Approval::Approved);
    // A file approved and since put back as main has it no longer looks as approved.
    fs::remove_file(root.join("features/dvic/frontend/week.css")).unwrap();
    commit(root, "without its styles");
    assert_eq!(
        approval(),
        Approval::Changed(vec!["features/dvic/frontend/week.css".to_owned()])
    );
    write(root, "features/dvic/frontend/week.css", ".week {}\n");
    commit(root, "its styles again");
    assert_eq!(approval(), Approval::Approved);
    // Once main has the same styles, the change no longer touches them, and they still look
    // as approved.
    git(root, &["switch", "-q", "main"]);
    write(root, "features/dvic/frontend/week.css", ".week {}\n");
    commit(root, "the week's styles");
    git(root, &["push", "-q", "origin", "main"]);
    git(root, &["switch", "-q", "keep-week"]);
    git(root, &["merge", "-q", "--no-edit", "main"]);
    assert_eq!(approval(), Approval::Approved);

    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    fixture.prepare(1).unwrap();
    write(
        &fixture.dir(1),
        "findings.md",
        "## Nit: features/dvic/frontend/Week.tsx:1 a clearer name\n",
    );
    take(root, 1, &Native).unwrap();
    let answers = fixture.dir(1).join("answers.md");
    let text = fs::read_to_string(&answers)
        .unwrap()
        .replace("name\nAnswer:", "name\nAnswer: fixed");
    fs::write(&answers, text).unwrap();
    write(
        root,
        "features/dvic/frontend/Week.tsx",
        "export const weeks = 2;\n",
    );
    commit(root, "a clearer name");
    git(root, &["push", "-q", "origin", "keep-week"]);
    let models = Models {
        model: "gpt-6.1-sol",
        security: None,
    };
    record(root, 1, &models, &fixture.github).unwrap();
    assert_eq!(
        approval(),
        Approval::Changed(vec!["features/dvic/frontend/Week.tsx".to_owned()])
    );
    let written = fs::read_to_string(fixture.scratch.join("pr-body.md")).unwrap();
    let body = pr::titled(&written).1;
    assert!(
        body.contains("· the UI changed after its preview: features/dvic/frontend/Week.tsx"),
        "the review's fix is noted, not shown again: {body}"
    );

    // A Nit's fix needs no other pass, so the review is done at this head, and only there.
    let unreviewed = |body: &str| {
        let head = fixture.head();
        crate::merge::unreviewed(root, body, &head, &Native).unwrap()
    };
    assert_eq!(unreviewed(body), None);
    assert_eq!(unreviewed("## Review\n\nNot reviewed: main failed\n"), None);
    let light = unreviewed("## Review\n\nTier light · not reviewed\n").unwrap();
    assert!(light.contains("is standard now"), "{light}");
    write(
        root,
        "features/dvic/frontend/Week.tsx",
        "export const weeks = 3;\n",
    );
    commit(root, "after the review");
    git(root, &["push", "-q", "origin", "keep-week"]);
    let later = unreviewed(body).unwrap();
    assert!(later.contains("before the latest commits"), "{later}");
    // Recording the pass again doesn't vouch for what came after it.
    let again = error(record(root, 1, &models, &fixture.github));
    assert!(again.contains("was recorded at"), "{again}");
}

#[test]
fn a_checkout_without_review_instructions_is_reviewed_by_the_clis_own() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    fs::remove_dir_all(root.join("tooling/review")).unwrap();
    write(
        root,
        "skills/dispatch-development/SKILL.md",
        "Review by tier.\n",
    );
    commit(root, "a skill");
    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    let ask = |source| Prepare {
        pass: 1,
        tier: None,
        over_cap: false,
        source,
    };
    let refused = error(prepare(root, &ask(None), &Native));
    assert!(refused.contains("no review instructions"), "{refused}");
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    prepare(root, &ask(Some(&source)), &Native).unwrap();
    let brief = fs::read_to_string(fixture.dir(1).join("brief.md")).unwrap();
    assert!(
        brief.contains(&source.join("tooling/review/rules.md").display().to_string()),
        "{brief}"
    );
}

#[test]
fn a_pass_never_taken_leaves_no_checkout_behind() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { page() }\n",
    );
    commit(root, "keep the week");
    git(root, &["push", "-q", "-u", "origin", "keep-week"]);
    fixture.prepare(1).unwrap();
    let worktrees = || {
        Checkout {
            root,
            runner: &Native,
        }
        .git(&["worktree", "list", "--porcelain"])
        .unwrap()
        .matches("worktree ")
        .count()
    };
    assert_eq!(worktrees(), 2);
    // Prepared again, as when the brief is lost, the pass keeps the checkout it has.
    fs::remove_file(fixture.dir(1).join("brief.md")).unwrap();
    fixture.prepare(1).unwrap();
    assert_eq!(worktrees(), 2);
    // Only a checkout that is there itself goes, never one a link in the pass's place names.
    let aside = fixture.scratch.join("aside");
    fs::rename(fixture.dir(1), &aside).unwrap();
    std::os::unix::fs::symlink(&aside, fixture.dir(1)).unwrap();
    discard(root, &fixture.scratch, &Native).unwrap();
    assert!(
        aside
            .join("checkout/features/dvic/backend/week.rs")
            .exists()
    );
    fs::remove_file(fixture.dir(1)).unwrap();
    fs::rename(&aside, fixture.dir(1)).unwrap();
    discard(root, &fixture.scratch, &Native).unwrap();
    assert!(!fixture.dir(1).join("checkout").exists());
    assert_eq!(worktrees(), 1);
    // A pass deleted with its checkout is prepared anew over what git remembers of it.
    fixture.prepare(1).unwrap();
    fs::remove_dir_all(fixture.dir(1)).unwrap();
    fixture.prepare(1).unwrap();
    assert!(
        fixture
            .dir(1)
            .join("checkout/tooling/review/brief.md")
            .exists()
    );
    discard(root, &fixture.scratch, &Native).unwrap();
    assert_eq!(worktrees(), 1);
    // A prepare that failed before it pinned the pass left a checkout of the head it had: the
    // next, at another head, replaces it.
    fs::remove_dir_all(fixture.dir(1)).unwrap();
    let decisions = fixture.scratch.join("decisions.md");
    let approved = fs::read_to_string(&decisions).unwrap();
    fs::remove_file(&decisions).unwrap();
    assert!(error(fixture.prepare(1)).contains("decisions.md is missing"));
    assert!(!fixture.dir(1).join("pass.json").exists());
    write(
        root,
        "features/dvic/backend/week.rs",
        "fn week() { page(); }\n",
    );
    commit(root, "a later push");
    git(root, &["push", "-q", "origin", "keep-week"]);
    fs::write(&decisions, approved).unwrap();
    fixture.prepare(1).unwrap();
    let read = Checkout {
        root: &fixture.dir(1).join("checkout"),
        runner: &Native,
    };
    assert_eq!(read.head().unwrap(), fixture.head());
    assert_eq!(worktrees(), 2);
}

#[test]
fn the_agent_docs_pr_is_published_reviewed_and_merged_with_no_check() {
    let fixture = Fixture::new();
    let (root, github) = (&fixture.root, &fixture.github);
    write(
        root,
        "skills/dispatch-development/SKILL.md",
        "Review by tier.\n",
    );
    commit(root, "a skill");
    // Nothing checks the docs, here or on GitHub: the PR is pushed as it is committed.
    let body = fixture.scratch.join("pr-body.md");
    let written = fs::read_to_string(&body).unwrap();
    fs::write(&body, written.replace("Not reviewed: yet", pr::PENDING)).unwrap();
    let published = pr::publish(root, false, &Environment::default(), github)
        .unwrap()
        .unwrap();
    assert_eq!(published.url, Github::PULL);
    let repository = ["--repo", Repository::AgentDocs.name()];
    assert_eq!(github.last()[3..6], ["7", repository[0], repository[1]]);
    crate::status::run(root, std::time::UNIX_EPOCH, github).unwrap();
    let waits = error(crate::merge::run(root, github));
    assert!(waits.contains("It isn't reviewed"), "{waits}");

    fixture.prepare(1).unwrap();
    write(&fixture.dir(1), "findings.md", "No findings.\n");
    take(root, 1, &Native).unwrap();
    let models = Models {
        model: "gpt-6.1-sol",
        security: None,
    };
    record(root, 1, &models, github).unwrap();
    crate::merge::run(root, github).unwrap();
    assert_eq!(
        github.last(),
        [
            "gh",
            "pr",
            "merge",
            "7",
            repository[0],
            repository[1],
            "--squash",
            "--match-head-commit",
            &fixture.head(),
        ]
    );
}

#[test]
fn a_change_approved_as_showing_nothing_new_says_why_in_its_pr() {
    use preview::Approval;
    let fixture = Fixture::new();
    let (root, github) = (&fixture.root, &fixture.github);
    write(
        root,
        "features/dvic/frontend/Week.tsx",
        "export const week = () => 1;\n",
    );
    let why = "a refactor: the week's page draws as it did";
    preview::approve(root, Some(why), &Native).unwrap();
    commit(root, "the week, refactored");
    assert_eq!(
        preview::approval(root, &Native).unwrap(),
        Approval::Unchanged(why.to_owned())
    );
    let body = fixture.scratch.join("pr-body.md");
    let written = fs::read_to_string(&body).unwrap();
    fs::write(&body, written.replace("Not reviewed: yet", pr::PENDING)).unwrap();
    let verification = || {
        pr::publish(root, false, &Environment::default(), github).unwrap();
        let (_, body) = github.edited.lock().unwrap().clone().unwrap();
        pr::section(&body, "Verification").unwrap().to_owned()
    };
    assert_eq!(verification(), format!("UI unchanged: {why}\n\nx"));
    // Merge finds the PR as `pr` published it, and stops only for what is still to come.
    let waits = error(crate::merge::run(root, github));
    assert!(waits.contains("It isn't reviewed"), "{waits}");
    // Shown and approved since, it claims so no longer.
    preview::approve(root, None, &Native).unwrap();
    assert_eq!(
        preview::approval(root, &Native).unwrap(),
        Approval::Approved
    );
    assert_eq!(verification(), "x");
    assert!(preview::approve(root, Some(" "), &Native).is_err());
}

#[test]
fn an_apps_screens_previewed_are_still_the_agents_to_show() {
    let fixture = Fixture::new();
    let root = &fixture.root;
    write(
        root,
        "android/relay/src/main/kotlin/com/dspdispatch/relay/ui/Home.kt",
        "class Home\n",
    );
    commit(root, "the app's home screen");
    // Nothing a browser shows, so `preview` takes no screenshot: the emulator's screen is
    // what the agent shows, which the CLI never sees.
    preview::run(root, &[], None, &[], &Native).unwrap();
    assert!(!preview::shown(root, &Native).unwrap());
}
