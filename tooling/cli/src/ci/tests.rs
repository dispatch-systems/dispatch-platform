use super::{landed::LANDS, logs::failing, *};
use std::{
    cell::{Cell, RefCell},
    fs,
    time::Instant,
};

/// GitHub as `landed` asks it, on a clock that moves only when it pauses: the branch's
/// merged PR, then main's run of its commit, which starts at `starts` and ends at `ends` in
/// `conclusion`, and that run's jobs. Between `down`'s times every call fails as GitHub
/// does when it's in trouble.
struct Github {
    merged: &'static str,
    conclusion: &'static str,
    jobs: String,
    starts: Duration,
    ends: Duration,
    down: std::ops::Range<Duration>,
    /// Whether a call while GitHub is down takes its whole timeout before failing, as one
    /// that hangs does, or fails at once.
    hangs: bool,
    started: Instant,
    clock: Cell<Duration>,
    asked: RefCell<Vec<Vec<String>>>,
    /// The checkout's name, its own for each fixture, so the marker `landed` leaves goes to
    /// a scratch folder no other test writes.
    name: Name,
}
/// A fixture's name, whose scratch folder goes with it.
struct Name(String);
impl Drop for Name {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(workspace::scratch(&self.0).unwrap());
    }
}
impl Github {
    fn new(merged: &'static str, (conclusion, jobs): (&'static str, String)) -> Self {
        Self {
            merged,
            conclusion,
            jobs,
            starts: Duration::ZERO,
            ends: Duration::ZERO,
            down: Duration::ZERO..Duration::ZERO,
            hangs: false,
            started: Instant::now(),
            clock: Cell::new(Duration::ZERO),
            asked: RefCell::new(vec![]),
            name: {
                static MADE: std::sync::atomic::AtomicUsize =
                    std::sync::atomic::AtomicUsize::new(0);
                let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                Name(format!("landed-test-{}-{made}", std::process::id()))
            },
        }
    }
    /// What `landed` left in the fixture's scratch folder.
    fn left(&self) -> Option<String> {
        fs::read_to_string(workspace::scratch(&self.name.0).unwrap().join(LANDED)).ok()
    }
    /// What `landed` answers, and what it said while it waited.
    fn landed(&self) -> (std::result::Result<(), String>, Vec<String>) {
        let mut out = vec![];
        let result =
            landed(Path::new(&self.name.0), self, &mut out).map_err(|error| error.to_string());
        let said = String::from_utf8(out).unwrap();
        (result, said.lines().map(str::to_owned).collect())
    }
}
impl Runner for Github {
    fn command(&self, args: &[&str], _: Option<&Path>, timeout: u64) -> Result<Vec<u8>> {
        self.asked
            .borrow_mut()
            .push(args.iter().map(|arg| (*arg).to_owned()).collect());
        let now = self.clock.get();
        if args[0] == "gh" && self.down.contains(&now) {
            if self.hangs {
                self.clock.set(now + Duration::from_secs(timeout));
            }
            let call = args[..3].join(" ");
            return Err(
                format!("{call} failed: dial tcp: lookup api.github.com: i/o timeout").into(),
            );
        }
        let (status, conclusion) = match now >= self.ends {
            true => ("completed", self.conclusion),
            false => ("in_progress", ""),
        };
        let run = format!(
            r#"[{{"databaseId":5,"headSha":"abc","status":"{status}","conclusion":"{conclusion}"}}]"#
        );
        let answer = match args {
            ["git", ..] => "change",
            ["gh", "pr", ..] => self.merged,
            ["gh", "run", "list", ..] if now < self.starts => "[]",
            ["gh", "run", "list", ..] => &run,
            ["gh", "run", "view", ..] => &self.jobs,
            // A job's log.
            _ => "",
        };
        Ok(answer.as_bytes().to_vec())
    }
    fn pause(&self, duration: Duration) {
        self.clock.set(self.clock.get() + duration);
    }
    fn now(&self) -> Instant {
        self.started + self.clock.get()
    }
}
fn jobs(conclusion: &'static str) -> (&'static str, String) {
    let job = format!(r#"{{"name":"core","databaseId":9,"conclusion":"{conclusion}"}}"#);
    (conclusion, format!(r#"{{"jobs":[{job}]}}"#))
}
const MERGED: &str = r#"[{"number":7,"mergeCommit":{"oid":"abc"}}]"#;
const MINUTE: Duration = Duration::from_secs(60);
#[test]
fn landed_waits_for_mains_run_of_the_merge_and_fails_when_that_run_failed() {
    // It asks for main's run of the commit the PR merged as, and waits until that ended.
    let github = Github {
        starts: MINUTE,
        ends: 3 * MINUTE,
        ..Github::new(MERGED, jobs("success"))
    };
    let (result, said) = github.landed();
    assert_eq!(result, Ok(()));
    assert_eq!(github.clock.get(), 3 * MINUTE);
    assert!(github.asked.borrow().iter().any(|args| {
        args[..3] == ["gh", "run", "list"]
            && args.windows(2).any(|pair| pair == ["--commit", "abc"])
    }));
    assert_eq!(
        said[..2],
        [
            "Waiting up to 25m 00s for main's run of the checks on abc, the commit #7 merged as.",
            "Still waiting for main's run of the checks on abc, the commit #7 merged as, \
                 2m 00s so far: run 5 is in_progress."
        ]
    );
    // It leaves how the run ended for `owed`, by the commit the PR merged as.
    let passed = r#"{"commit":"abc","run":5,"result":"passed"}"#;
    assert_eq!(github.left().as_deref(), Some(passed));
    // A run that failed is an error, so what waits on the command hears of it: one that
    // failed before it had a job to fail in too.
    let github = Github::new(MERGED, jobs("failure"));
    let (result, _) = github.landed();
    assert_eq!(
        result.unwrap_err(),
        "main's checks ended in failure on abc, the commit #7 merged as."
    );
    let failed = r#"{"commit":"abc","run":5,"result":"failed"}"#;
    assert_eq!(github.left().as_deref(), Some(failed));
    let startup = ("startup_failure", r#"{"jobs":[]}"#.to_owned());
    let github = Github::new(MERGED, startup);
    let (result, _) = github.landed();
    assert_eq!(
        result.unwrap_err(),
        "main's checks ended in startup_failure on abc, the commit #7 merged as."
    );
    assert_eq!(github.left().as_deref(), Some(failed));
    // A branch whose PR hasn't merged has no such run to wait for, and leaves nothing.
    let github = Github::new("[]", jobs("success"));
    assert!(
        github
            .landed()
            .0
            .unwrap_err()
            .contains("change has no merged PR")
    );
    assert_eq!(github.clock.get(), Duration::ZERO);
    assert_eq!(github.left(), None);
}
#[test]
fn landed_says_how_the_run_goes_waits_through_github_not_answering_and_stops_on_its_own() {
    // GitHub stops answering for five minutes, before it named the merge and after: the
    // wait goes on through it, saying so, and ends with the run.
    for down in [Duration::ZERO..5 * MINUTE, 4 * MINUTE..9 * MINUTE] {
        let github = Github {
            ends: 10 * MINUTE,
            down: down.clone(),
            ..Github::new(MERGED, jobs("success"))
        };
        let (result, said) = github.landed();
        assert_eq!(result, Ok(()), "{down:?}");
        let call = if down.start == Duration::ZERO {
            "pr"
        } else {
            "run"
        };
        let unanswered = format!(
            "GitHub didn't answer: `gh {call} list` failed on all 3 tries: dial tcp: lookup \
                 api.github.com: i/o timeout."
        );
        assert!(
            said.iter().any(|line| line.ends_with(&unanswered)),
            "{said:#?}"
        );
    }
    // A run that never ends stops the wait well before a background command is cut off,
    // having said every two minutes how it went, and saying to run it again.
    let github = Github {
        ends: Duration::MAX,
        ..Github::new(MERGED, jobs("success"))
    };
    let (result, said) = github.landed();
    assert_eq!(
        result.unwrap_err(),
        "main's run of the checks on abc, the commit #7 merged as hasn't ended after 25m 00s \
             (run 5 is in_progress): `dispatchdev landed` again waits on, or look at the run on \
             GitHub."
    );
    assert!(github.clock.get() < 26 * MINUTE);
    assert_eq!(
        github.left(),
        None,
        "a run that hasn't ended leaves nothing"
    );
    let progress: Vec<_> = said
        .iter()
        .filter_map(|line| Some(line.split_once("merged as, ")?.1.split_once(" so far")?.0))
        .map(str::to_owned)
        .collect();
    assert_eq!(
        progress,
        (1..=12)
            .map(|n| format!("{}m 00s", 2 * n))
            .collect::<Vec<_>>()
    );
    // GitHub hanging on every call from the run's start: each try is cut to what is left,
    // so the wait still ends at its limit, not tries' worth of minutes after it.
    let github = Github {
        ends: Duration::MAX,
        down: 30 * Duration::from_secs(1)..Duration::MAX,
        hangs: true,
        ..Github::new(MERGED, jobs("success"))
    };
    let (result, _) = github.landed();
    assert!(result.unwrap_err().contains("hasn't ended after 25m 00s"));
    assert!(
        github.clock.get() <= LANDS + Duration::from_secs(1),
        "{:?}",
        github.clock.get()
    );
}
/// GitHub with one run of the checks on commit `abc`, as `gh run list` and `gh run view`
/// tell it.
struct Checks {
    run: &'static str,
    jobs: &'static str,
}
impl Runner for Checks {
    fn command(&self, args: &[&str], _: Option<&Path>, _: u64) -> Result<Vec<u8>> {
        let run = format!(r#"[{{"databaseId":5,"headSha":"abc",{}}}]"#, self.run);
        Ok(match args {
            ["gh", "run", "list", ..] => run.into_bytes(),
            _ => self.jobs.as_bytes().to_vec(),
        })
    }
}
#[test]
fn a_run_github_never_started_is_told_from_one_that_goes_on() {
    let at = |seconds: u64| UNIX_EPOCH + Duration::from_secs(seconds);
    let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
    let pending = |run, jobs, head, now| {
        pending(Path::new("."), "change", head, now, &Checks { run, jobs }).unwrap()
    };
    // Queued at 20:49:10 on 11 November 2026, which is 1794430150, and given no job.
    let queued = r#""status":"queued","conclusion":"","startedAt":"2026-11-11T20:49:10Z""#;
    let (none, some) = (r#"{"jobs":[]}"#, r#"{"jobs":[{"name":"changes"}]}"#);
    assert_eq!(
        pending(queued, none, "abc", at(1_794_430_150 + 599)),
        Some(Pending::Running(Duration::from_secs(599))),
        "a run may take minutes to start"
    );
    assert_eq!(
        pending(queued, none, "abc", at(1_794_430_150 + 2 * 3_600)),
        Some(Pending::Dropped {
            run: 5,
            waited: minutes(120)
        })
    );
    assert_eq!(
        pending(queued, some, "abc", at(1_794_430_150 + 2 * 3_600)),
        Some(Pending::Running(minutes(120))),
        "a run with a job started, however long it waits for a runner"
    );
    // Across a leap day: queued ten seconds before 1 March 2028, read ten minutes into it.
    let leap = r#""status":"queued","conclusion":"","startedAt":"2028-02-29T23:59:50Z""#;
    assert_eq!(
        pending(leap, none, "abc", at(1_835_482_200)),
        Some(Pending::Dropped {
            run: 5,
            waited: Duration::from_secs(610)
        })
    );
    // Only the pushed head's run counts, and only until it ended.
    assert_eq!(
        pending(queued, none, "def", at(1_794_430_150 + 7_200)),
        None
    );
    let ended = r#""status":"completed","conclusion":"failure","startedAt":"2026-11-11T20:49:10Z""#;
    assert_eq!(pending(ended, none, "abc", at(1_794_430_150 + 7_200)), None);
}
const OLD: &str = "aaaa111122223333444455556666777788889999";
const EARLIER: &str = "cccc111122223333444455556666777788889999";
const HEAD: &str = "bbbb111122223333444455556666777788889999";
/// The branch `change`, pushed at `HEAD`, which replaced `OLD` and `EARLIER`, and GitHub with
/// run 4 on `OLD`, which failed, and none on `EARLIER`.
struct Pushed {
    /// What `gh run list` gives of the newest run.
    newest: String,
    /// What it gives of the newest run that failed.
    failed: String,
    /// What it gives of the head's own push, when that failed.
    refused: &'static str,
    jobs: &'static str,
}
/// Run 4, on `OLD`, which failed.
fn old() -> String {
    format!(r#"[{{"databaseId":4,"headSha":"{OLD}","status":"completed","conclusion":"failure"}}]"#)
}
impl Pushed {
    /// The newest run 5, on `HEAD`, with `fields`, or run 4 when the head's has none yet; the
    /// newest that failed run 4 when `failed`, else none.
    fn new(head: Option<&str>, failed: bool) -> Self {
        Self {
            newest: head.map_or_else(old, |fields| {
                format!(r#"[{{"databaseId":5,"headSha":"{HEAD}",{fields}}}]"#)
            }),
            failed: if failed { old() } else { "[]".to_owned() },
            refused: "[]",
            jobs: r#"{"jobs":[{"name":"core","databaseId":9,"conclusion":"success"}]}"#,
        }
    }
    /// What `dispatchdev ci` says, with `commit` named, at `now`, line by line.
    fn ci(&self, commit: Option<&str>, now: SystemTime) -> Result<Vec<String>> {
        let mut out = vec![];
        run(Path::new("."), commit, now, self, &mut out)?;
        Ok(String::from_utf8(out)?.lines().map(str::to_owned).collect())
    }
}
impl Runner for Pushed {
    fn command(&self, args: &[&str], _: Option<&Path>, _: u64) -> Result<Vec<u8>> {
        let filter = |flag: &str| {
            args.windows(2)
                .find(|pair| pair[0] == flag)
                .map(|pair| pair[1])
        };
        let answer = match args {
            ["git", "branch", "--show-current"] => "change".to_owned(),
            ["git", "status", "--porcelain"] => String::new(),
            ["git", "rev-parse", "HEAD"] => HEAD.to_owned(),
            ["git", "rev-parse", "--verify", "-q", rev] => {
                match rev.strip_suffix("^{commit}") {
                    Some(commit) => [OLD, EARLIER, HEAD]
                        .into_iter()
                        .find(|full| full.starts_with(commit))
                        .ok_or("git rev-parse failed")?
                        .to_owned(),
                    // The branch as pushed.
                    None => HEAD.to_owned(),
                }
            }
            ["gh", "run", "list", ..] => match (filter("--status"), filter("--commit")) {
                (Some("failure"), None) => self.failed.clone(),
                (Some("failure"), Some(HEAD)) => self.refused.to_owned(),
                (None, Some(OLD)) => old(),
                (None, Some(_)) => "[]".to_owned(),
                (None, None) => self.newest.clone(),
                _ => return Err(format!("unexpected {args:?}").into()),
            },
            ["gh", "run", "view", ..] => self.jobs.to_owned(),
            _ => return Err(format!("unexpected {args:?}").into()),
        };
        Ok(answer.into_bytes())
    }
}
#[test]
fn a_run_on_a_head_since_replaced_is_said_to_count_no_longer() {
    let now = UNIX_EPOCH + Duration::from_secs(1_794_430_150);
    let passed = Some(r#""status":"completed","conclusion":"success""#);
    let replaced = |standing: &str| {
        format!(
            "Run 4 is on aaaa111122, which bbbb111122 replaced: its results no longer count; \
                 the head's run is {standing}."
        )
    };
    let nothing = "Nothing failed on bbbb111122.".to_owned();
    // T3 names the short commit of the head a run's notice was for.
    let ci = |pushed: Pushed, commit| pushed.ci(commit, now).unwrap();
    assert_eq!(
        ci(Pushed::new(passed, false), Some("aaaa111")),
        [replaced("passed"), nothing.clone()]
    );
    assert_eq!(
        ci(Pushed::new(passed, false), Some("cccc111")),
        [
            "cccc111122 is no longer the PR's head: bbbb111122 replaced it, and the head's \
                 run is passed."
                .to_owned(),
            nothing.clone()
        ]
    );
    assert_eq!(
        ci(Pushed::new(passed, false), Some("bbbb111")),
        std::slice::from_ref(&nothing)
    );
    assert_eq!(
        Pushed::new(passed, false)
            .ci(Some("dddd111"), now)
            .unwrap_err()
            .to_string(),
        "dddd111 names no commit in this checkout."
    );
    // Unnamed, the newest run that failed is the one T3 told of, until the head's passed.
    assert_eq!(
        ci(Pushed::new(passed, true), None),
        std::slice::from_ref(&nothing)
    );
    assert_eq!(ci(Pushed::new(passed, false), None), [nothing]);
    // The head's run is told as it stands, and then reported as usual.
    let going = r#""status":"in_progress","conclusion":"","startedAt":"2026-11-11T20:49:10Z""#;
    assert_eq!(
        Pushed::new(Some(going), true)
            .ci(None, now + Duration::from_secs(90))
            .unwrap(),
        [
            replaced("running for 1m 30s"),
            "Nothing failed on bbbb111122 so far: the run has gone on for 1m 30s.".to_owned()
        ]
    );
    assert_eq!(
        ci(Pushed::new(None, true), None),
        [
            replaced("not started yet"),
            "No checks have started on bbbb111122 yet.".to_owned()
        ]
    );
}
#[test]
fn ci_says_how_to_start_checks_github_never_started() {
    // Queued at 20:49:10 on 11 November 2026, which is 1794430150, and given no job.
    let queued = r#""status":"queued","conclusion":"","startedAt":"2026-11-11T20:49:10Z""#;
    let dropped = Pushed {
        jobs: r#"{"jobs":[]}"#,
        ..Pushed::new(Some(queued), false)
    };
    let now = UNIX_EPOCH + Duration::from_secs(1_794_430_150 + 2 * 3_600);
    assert_eq!(
        dropped.ci(None, now).unwrap(),
        [
            "GitHub never started the checks on bbbb111122: run 5 has been queued without a \
                 job for 120m 00s."
                .to_owned(),
            "Next:".to_owned(),
            "  - GitHub refuses to cancel that run or run it again, and it never starts: \
                 `gh pr close change && gh pr reopen change` starts the checks again on the same \
                 commit, once"
                .to_owned(),
        ]
    );
}
#[test]
fn ci_names_a_workflow_file_github_refused() {
    // GitHub files the push of a workflow file it can't read as a failed run named by the
    // file's path, beside any other workflow's own failure, and starts no check on the PR.
    let refused = Pushed {
        refused: r#"[{"databaseId":7,"name":"Security"},
            {"databaseId":6,"name":".github/workflows/checks.yml"}]"#,
        ..Pushed::new(None, false)
    };
    assert_eq!(
        refused.ci(None, UNIX_EPOCH).unwrap(),
        [
            "GitHub refused .github/workflows/checks.yml as bbbb111122 has it, and started no \
                 check."
                .to_owned(),
            "Next:".to_owned(),
            "  - https://github.com/dispatch-systems/dispatch-platform/actions/runs/6 says what \
                 GitHub refused in .github/workflows/checks.yml: fix it, commit, and \
                 `dispatchdev pr`"
                .to_owned(),
        ]
    );
}
#[test]
fn a_failed_job_names_the_step_it_failed_in() {
    // A job whose sandbox could not be installed never reached its tests: the step says so.
    let jobs = r#"{"jobs":[{"name":"api (1)","databaseId":9,"conclusion":"failure","steps":[
            {"name":"Set up job","conclusion":"success"},
            {"name":"Run ./.github/actions/setup-support-sandbox","conclusion":"failure",
             "startedAt":"2026-11-11T23:07:13Z","completedAt":"2026-11-11T23:07:31Z"},
            {"name":"Run npm run check:ci -- api 1/2","conclusion":"skipped"}]}]}"#;
    let run = |run| {
        latest(
            Path::new("."),
            "change",
            "pull_request",
            None,
            false,
            &Checks { run, jobs },
        )
        .unwrap()
        .unwrap()
    };
    let going = run(r#""status":"in_progress","conclusion":"","startedAt":"2026-11-11T23:06:00Z""#);
    assert_eq!(
        going.failed[0].title(),
        "api (1) (failure in `Run ./.github/actions/setup-support-sandbox`)"
    );
    // GitHub runs a failed job again only once its whole run ended.
    let ended =
        run(r#""status":"completed","conclusion":"failure","startedAt":"2026-11-11T23:06:00Z""#);
    assert!(going.rerun().contains("once the run ended"));
    assert_eq!(ended.rerun(), "`gh run rerun 5 --failed`");
}
#[test]
fn a_failure_is_mains_only_when_main_fails_the_same_tests() {
    let log = |tests: &[(&str, &str)]| {
        tests
            .iter()
            .map(|(worker, test)| {
                format!(
                    "2026-11-07T04:45:05.9Z   ✘  {worker} {test} (7.8s)\n\
                         2026-11-07T04:45:06.6Z     Error: disposed\n\
                         2026-11-07T04:45:07.0Z [fail] test:ui (41.6s)\n"
                )
            })
            .collect::<String>()
    };
    let reload = "meal-breaks.spec.ts:594:1 › survives a reload";
    let home = "home.spec.ts:3:1 › opens";
    let ours = lines(&log(&[("22", reload)]), None);
    assert_eq!(failing(&ours), [format!("✘ {reload}")]);
    let shared = |theirs: &[(&str, &str)]| same_way(&ours, &lines(&log(theirs), None));
    assert_eq!(
        shared(&[("7", reload), ("3", home)]),
        Some(true),
        "another worker, another duration"
    );
    assert_eq!(
        shared(&[("3", home)]),
        Some(false),
        "the same wrapper and error lines aren't the same test"
    );
    // A log that names nothing that failed can't say.
    assert_eq!(shared(&[]), None);
    assert_eq!(
        failing(
            &[
                "cargo audit denies:",
                "- RUSTSEC-2026-0012 on time 0.3.41",
                "- yanked ring 0.17.9",
                "- not after the list",
            ][..3]
        ),
        ["- RUSTSEC-2026-0012 on time 0.3.41", "- yanked ring 0.17.9"]
    );
    assert_eq!(
        failing(&[
            "error[E0308]: mismatched types",
            "error: could not compile `core`"
        ]),
        ["error[E0308]: mismatched types"]
    );
    assert!(
        failing(&lines(
            "2026-11-07T04:45:07.0Z [fail] test:ui (41.6s)\n",
            None
        ))
        .is_empty()
    );
    // Of a job's whole log, only what its failed step wrote is read, without its colours:
    // an action that fails says so in words of its own, and the steps after it, which may
    // start in the second it ended, aren't its own.
    let step = (
        "2026-11-10T20:22:39Z".to_owned(),
        "2026-11-10T20:22:40Z".to_owned(),
    );
    assert_eq!(
        lines(
            "\u{feff}2026-11-10T20:22:38.9Z Set up job\n\
                 2026-11-10T20:22:39.2Z ##[group]Run actions/cache/restore@55cc834\n\
                 2026-11-10T20:22:39.3Z \u{1b}[31;1mFAIL\u{1b}[0m [ 1.256s] review::tests::x\n\
                 2026-11-10T20:22:40.1Z ##[error]Cache restore failed\n\
                 2026-11-10T20:22:40.2Z ##[group]Run sccache --show-stats\n\
                 2026-11-10T20:22:40.3Z Compile requests 0\n\
                 2026-11-10T20:22:41.0Z Post job cleanup.\n",
            Some(&step)
        ),
        [
            "##[group]Run actions/cache/restore@55cc834",
            "FAIL [ 1.256s] review::tests::x",
            "##[error]Cache restore failed"
        ]
    );
    assert_eq!(
        failing(&["thread 'week' (18381410) panicked at a.rs:3:5:"]),
        ["thread 'week' panicked at a.rs:3:5:"]
    );
}
