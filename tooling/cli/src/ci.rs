//! `dispatchdev ci`: why the checks on the checkout's PR head failed. Each failed job with the
//! end of its failing step's log, as soon as the job ended, and whether `main`'s latest finished
//! run fails the same job: then the fix is `main`'s, in its own PR, and the change's job runs
//! again once it merged. A run GitHub created and never gave a job is told apart from one that
//! goes on. `dispatchdev landed`: how `main`'s own run of a merged change ended.
mod landed;
mod logs;

pub use landed::{LANDED, Landed, Outcome, landed, landing};

use crate::{REPOSITORY, Result, Runner, github, merge::short, review, workspace};
use logs::{lines, log, same_way};
use serde_json::Value;
use std::{
    io::Write,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// The workflow whose jobs a PR needs.
const WORKFLOW: &str = "checks.yml";
/// How much of a failed job's log is shown: its last lines.
const LINES: usize = 40;
/// How long a run may stay queued without a job before GitHub is taken to have dropped it: a
/// run's first job starts within seconds, and within three minutes at the slowest.
const STARTS: Duration = Duration::from_secs(10 * 60);

/// A run of the checks, and its failed jobs by name and id.
struct Run {
    id: u64,
    head: String,
    /// How GitHub says it is getting on: `queued`, `in_progress`, `completed`.
    status: String,
    /// When GitHub started it, as it writes the time.
    started: String,
    /// Whether it has a job yet: GitHub gives a run it started its jobs at once.
    jobs: bool,
    done: bool,
    /// What it came to once done: a run can fail before it has a job to fail in.
    conclusion: String,
    failed: Vec<Failed>,
}
/// A job that ended without passing: failed, timed out or cancelled.
struct Failed {
    name: String,
    id: u64,
    conclusion: String,
    /// Its first step that didn't pass.
    step: Option<Step>,
}
struct Step {
    name: String,
    /// When it started and ended, as GitHub tells the second.
    span: (String, String),
}
impl Failed {
    /// The job as a failure is headed: its name, how it ended, and the step it ended in, which
    /// tells a setup that failed before the tests from a test that failed.
    fn title(&self) -> String {
        let step = self.step.as_ref();
        format!(
            "{} ({}{})",
            self.name,
            self.conclusion,
            step.map_or_else(String::new, |step| format!(" in `{}`", step.name))
        )
    }
    /// The lines of its log that its failed step wrote.
    fn lines(&self, log: &str) -> Vec<String> {
        lines(log, self.step.as_ref().map(|step| &step.span))
    }
}
/// How a run of the checks that hasn't ended is getting on.
#[derive(Debug, PartialEq, Eq)]
pub enum Pending {
    /// GitHub has left it queued without a job for this long, longer than any run takes to
    /// start: it never starts such a run, and refuses to cancel it or run it again.
    Dropped { run: u64, waited: Duration },
    /// It goes on, for this long so far.
    Running(Duration),
}
impl Run {
    /// How it is getting on at `now`, while it hasn't ended.
    fn pending(&self, now: SystemTime) -> Pending {
        let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
        let started = seconds(&self.started).map_or(now, Duration::from_secs);
        let waited = now.saturating_sub(started);
        if !self.jobs && waited >= STARTS {
            Pending::Dropped {
                run: self.id,
                waited,
            }
        } else {
            Pending::Running(waited)
        }
    }
    /// The command that runs its failed jobs again, which GitHub refuses while the run goes on.
    fn rerun(&self) -> String {
        format!(
            "`gh run rerun {} --failed`{}",
            self.id,
            if self.done {
                ""
            } else {
                ", once the run ended: GitHub refuses it before"
            }
        )
    }
}
/// The seconds since 1970 of a time as GitHub writes it, `2026-11-11T20:49:10Z`.
fn seconds(time: &str) -> Option<u64> {
    let number = |at: usize, length: usize| time.get(at..at + length)?.parse::<u64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 2)?, number(8, 2)?);
    // The days to it, in years that start in March, so a leap day ends one.
    let year = year - u64::from(month <= 2);
    let days =
        year * 365 + year / 4 - year / 100 + year / 400 + (153 * ((month + 9) % 12) + 2) / 5 + day
            - 719_469;
    Some(days * 86_400 + number(11, 2)? * 3_600 + number(14, 2)? * 60 + number(17, 2)?)
}
/// What starts the checks GitHub dropped on `branch`'s PR again: a new event on the PR, on the
/// same commit, so its review stands.
pub fn restart(branch: &str) -> String {
    format!(
        "GitHub refuses to cancel that run or run it again, and it never starts: `gh pr close \
         {branch} && gh pr reopen {branch}` starts the checks again on the same commit, once"
    )
}
/// A workflow file GitHub refused as a commit has it. It starts no check on that commit then,
/// and files a failed run of the push under the file's path, whose page alone says why.
#[derive(Debug, PartialEq, Eq)]
pub struct Refused {
    pub run: u64,
    pub file: String,
}
impl Refused {
    /// What gets the checks to start.
    pub fn mend(&self) -> String {
        format!(
            "https://github.com/{REPOSITORY}/actions/runs/{} says what GitHub refused in {}: \
             fix it, commit, and `dispatchdev pr`",
            self.run, self.file
        )
    }
}
/// The workflow file GitHub refused as `head`, the pushed head of `branch`, has it, when the
/// head has no run of the checks for that.
pub fn refused(
    root: &Path,
    branch: &str,
    head: &str,
    runner: &dyn Runner,
) -> Result<Option<Refused>> {
    let list = [
        "run",
        "list",
        "--branch",
        branch,
        "--commit",
        head,
        "--event",
        "push",
        "--status",
        "failure",
        "--json",
        "databaseId,name",
    ];
    let runs: Vec<Value> = serde_json::from_str(&gh(root, &list, runner)?)?;
    // A run of a file GitHub could read is named as the workflow names itself.
    Ok(runs.iter().find_map(|run| {
        let file = run["name"].as_str()?;
        file.starts_with(".github/workflows/").then_some(Refused {
            run: run["databaseId"].as_u64()?,
            file: file.to_owned(),
        })
    }))
}
/// How the checks on `head`, the pushed head of `branch`'s PR, are getting on at `now`, while
/// they haven't ended.
pub fn pending(
    root: &Path,
    branch: &str,
    head: &str,
    now: SystemTime,
    runner: &dyn Runner,
) -> Result<Option<Pending>> {
    Ok(latest(root, branch, "pull_request", None, false, runner)?
        .filter(|run| run.head == head && !run.done)
        .map(|run| run.pending(now)))
}
fn gh(root: &Path, args: &[&str], runner: &dyn Runner) -> Result<String> {
    github::call(runner, root, &[args, &["--repo", REPOSITORY]].concat())
}
/// The newest run of the checks on `branch` for `event` that `filters` of `gh run list` keep,
/// with its `fields`.
fn newest(
    root: &Path,
    branch: &str,
    event: &str,
    filters: &[&str],
    fields: &str,
    runner: &dyn Runner,
) -> Result<Option<Value>> {
    let list = [
        "run",
        "list",
        "--workflow",
        WORKFLOW,
        "--branch",
        branch,
        "--event",
        event,
        "--limit",
        "1",
        "--json",
        fields,
    ];
    let runs: Vec<Value> =
        serde_json::from_str(&gh(root, &[&list[..], filters].concat(), runner)?)?;
    Ok(runs.into_iter().next())
}
/// The newest run of the checks on `branch` for `event`, or the newest `finished` one: of
/// `commit` alone when one is named.
fn latest(
    root: &Path,
    branch: &str,
    event: &str,
    commit: Option<&str>,
    finished: bool,
    runner: &dyn Runner,
) -> Result<Option<Run>> {
    let mut filters = vec![];
    if finished {
        filters.extend(["--status", "completed"]);
    }
    if let Some(commit) = commit {
        filters.extend(["--commit", commit]);
    }
    let fields = "databaseId,headSha,status,conclusion,startedAt";
    let Some(run) = newest(root, branch, event, &filters, fields, runner)? else {
        return Ok(None);
    };
    let id = run["databaseId"].as_u64().ok_or("A run without an id")?;
    let jobs: Value = serde_json::from_str(&gh(
        root,
        &["run", "view", &id.to_string(), "--json", "jobs"],
        runner,
    )?)?;
    let jobs = jobs["jobs"].as_array().map_or(&[][..], Vec::as_slice);
    let failed = jobs
        .iter()
        .filter(|job| {
            matches!(
                job["conclusion"].as_str(),
                Some("failure" | "timed_out" | "cancelled" | "startup_failure")
            )
        })
        .filter_map(|job| {
            let step = job["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|step| !matches!(step["conclusion"].as_str(), Some("success" | "skipped")))
                .find_map(|step| {
                    Some(Step {
                        name: step["name"].as_str()?.to_owned(),
                        span: (
                            step["startedAt"].as_str()?.to_owned(),
                            step["completedAt"].as_str()?.to_owned(),
                        ),
                    })
                });
            Some(Failed {
                name: job["name"].as_str()?.to_owned(),
                id: job["databaseId"].as_u64()?,
                conclusion: job["conclusion"].as_str()?.to_owned(),
                step,
            })
        })
        .collect();
    Ok(Some(Run {
        id,
        head: run["headSha"].as_str().unwrap_or_default().to_owned(),
        status: run["status"].as_str().unwrap_or_default().to_owned(),
        started: run["startedAt"].as_str().unwrap_or_default().to_owned(),
        jobs: !jobs.is_empty(),
        done: run["status"] == "completed",
        conclusion: run["conclusion"].as_str().unwrap_or_default().to_owned(),
        failed,
    }))
}

/// A run of the checks on a commit the PR's head replaced, or the commit alone when it had none.
struct Replaced {
    run: Option<u64>,
    commit: String,
}
impl Replaced {
    /// The line that says so before the head's `run` is told, as it stands at `now`.
    fn line(&self, head: &str, run: Option<&Run>, now: SystemTime) -> String {
        let standing = match run {
            None => "not started yet".to_owned(),
            Some(run) if !run.done => match run.pending(now) {
                Pending::Dropped { .. } => "never started".to_owned(),
                Pending::Running(waited) => {
                    format!("running for {}", workspace::duration(waited))
                }
            },
            Some(run) => match run.conclusion.as_str() {
                "success" => "passed".to_owned(),
                "failure" => "failed".to_owned(),
                conclusion => conclusion.replace('_', " "),
            },
        };
        let (old, new) = (short(&self.commit), short(head));
        match self.run {
            Some(id) => format!(
                "Run {id} is on {old}, which {new} replaced: its results no longer count; the \
                 head's run is {standing}."
            ),
            None => format!(
                "{old} is no longer the PR's head: {new} replaced it, and the head's run is \
                 {standing}."
            ),
        }
    }
}
/// The run on `commit`, when one is named, else `branch`'s newest that failed, when either is on
/// a commit other than `head`, the PR's: GitHub tells a run's results however old its head.
fn replaced(
    root: &Path,
    branch: &str,
    head: &str,
    commit: Option<&str>,
    runner: &dyn Runner,
) -> Result<Option<Replaced>> {
    let id = |run: &Value| run["databaseId"].as_u64();
    let Some(commit) = commit else {
        let failed = newest(
            root,
            branch,
            "pull_request",
            &["--status", "failure"],
            "databaseId,headSha",
            runner,
        )?;
        return Ok(failed
            .filter(|run| run["headSha"] != head)
            .map(|run| Replaced {
                run: id(&run),
                commit: run["headSha"].as_str().unwrap_or_default().to_owned(),
            }));
    };
    let commit = workspace::git(
        runner,
        root,
        &[
            "rev-parse",
            "--verify",
            "-q",
            &format!("{commit}^{{commit}}"),
        ],
    )
    .map_err(|_| format!("{commit} names no commit in this checkout."))?;
    if commit == head {
        return Ok(None);
    }
    let on = newest(
        root,
        branch,
        "pull_request",
        &["--commit", &commit],
        "databaseId",
        runner,
    )?;
    Ok(Some(Replaced {
        run: on.as_ref().and_then(id),
        commit,
    }))
}

/// `dispatchdev ci [<commit>]`: why the checks on the PR's head failed, said first when the
/// commit named, or the newest run that failed, is on a head since replaced.
pub fn run(
    root: &Path,
    commit: Option<&str>,
    now: SystemTime,
    runner: &dyn Runner,
    out: &mut dyn Write,
) -> Result<()> {
    let branch = workspace::text(runner, &["git", "branch", "--show-current"], Some(root))?;
    if branch == "main" {
        if commit.is_some() {
            return Err(
                "On main, `dispatchdev ci` reads main's latest run: name no commit.".into(),
            );
        }
        return main(root, now, runner);
    }
    let (branch, head) = review::pushed(root, runner)?;
    let run =
        latest(root, &branch, "pull_request", None, false, runner)?.filter(|run| run.head == head);
    // Unnamed, an old head's failure is told only while the head's own run hasn't passed:
    // after that it is history.
    let passed = run
        .as_ref()
        .is_some_and(|run| run.done && run.conclusion == "success");
    if (commit.is_some() || !passed)
        && let Some(replaced) = replaced(root, &branch, &head, commit, runner)?
    {
        writeln!(out, "{}", replaced.line(&head, run.as_ref(), now))?;
    }
    let Some(run) = run else {
        match refused(root, &branch, &head, runner)? {
            Some(refused) => {
                writeln!(
                    out,
                    "GitHub refused {} as {} has it, and started no check.",
                    refused.file,
                    short(&head)
                )?;
                writeln!(out, "{}", workspace::next(&[refused.mend()]))?;
            }
            None => writeln!(out, "No checks have started on {} yet.", short(&head))?,
        }
        return Ok(());
    };
    let pending = (!run.done).then(|| run.pending(now));
    if let Some(Pending::Dropped { run, waited }) = pending {
        writeln!(
            out,
            "GitHub never started the checks on {}: run {run} has been queued without a job for {}.",
            short(&head),
            workspace::duration(waited)
        )?;
        writeln!(out, "{}", workspace::next(&[restart(&branch)]))?;
        return Ok(());
    }
    if run.failed.is_empty() {
        writeln!(
            out,
            "Nothing failed on {}{}.",
            short(&head),
            so_far(pending)
        )?;
        return Ok(());
    }
    let main = latest(root, "main", "push", None, true, runner)?;
    let log = |job: u64| log(root, job, runner);
    let others = run
        .failed
        .iter()
        .any(|job| job.name != crate::merge::REQUIRED);
    let (mut own, mut shared, mut unsure) = (0, 0, 0);
    for job in &run.failed {
        // The gate fails whenever another job does; alone, its own steps failed.
        if job.name == crate::merge::REQUIRED && others {
            writeln!(
                out,
                "FAIL {}: it fails because the jobs above did",
                job.name
            )?;
            continue;
        }
        let failed = job.lines(&log(job.id));
        let verdict = match main
            .as_ref()
            .and_then(|main| main.failed.iter().find(|failed| failed.name == job.name))
        {
            None if main.is_none() => {
                unsure += 1;
                "main has no finished run to compare with"
            }
            None => {
                own += 1;
                "the change's own: main's latest run passes it"
            }
            Some(theirs) => match same_way(&failed, &theirs.lines(&log(theirs.id))) {
                None => {
                    unsure += 1;
                    "main's latest run fails it too; its log doesn't say whether the same way"
                }
                Some(true) => {
                    shared += 1;
                    "main's latest run fails it the same way"
                }
                Some(false) => {
                    own += 1;
                    "the change's own: main's latest run fails it, but not the same way"
                }
            },
        };
        writeln!(out, "FAIL {}: {verdict}", job.title())?;
        for line in &failed[failed.len().saturating_sub(LINES)..] {
            writeln!(out, "    {line}")?;
        }
    }
    let mut next = vec![];
    if own > 0 {
        next.push(format!(
            "Fix what is the change's own, commit, and push with `dispatchdev pr`; a flake \
                 unrelated to the diff runs again once, {}",
            run.rerun()
        ));
    }
    if unsure > 0 {
        next.push(
            "Compare the logs where it couldn't: failing the same way as main is main's to \
             fix, otherwise the change's own"
                .to_owned(),
        );
    }
    if shared > 0 {
        next.push(format!(
            "What main fails the same way is main's to fix, at once, in its own PR; once it \
             merged, {}",
            run.rerun()
        ));
    }
    writeln!(out, "{}", workspace::next(&next))?;
    Ok(())
}

/// `dispatchdev ci` on `main`: why main's latest run of the checks failed, which is main's to
/// fix at once.
fn main(root: &Path, now: SystemTime, runner: &dyn Runner) -> Result<()> {
    let Some(run) = latest(root, "main", "push", None, false, runner)? else {
        println!("main has no run of the checks yet.");
        return Ok(());
    };
    if run.failed.is_empty() {
        println!(
            "Nothing failed in main's latest run, on {}{}.",
            short(&run.head),
            so_far((!run.done).then(|| run.pending(now)))
        );
        return Ok(());
    }
    report(root, &run, runner);
    println!(
        "{}",
        workspace::next(&[format!(
            "It blocks every PR: fix it at once in its own PR off main, merged with no review; \
             a flake unrelated to its commit runs again once, {}",
            run.rerun()
        )])
    );
    Ok(())
}
/// What follows "Nothing failed" of a run that hasn't ended.
fn so_far(pending: Option<Pending>) -> String {
    match pending {
        None => String::new(),
        Some(Pending::Running(waited)) => format!(
            " so far: the run has gone on for {}",
            workspace::duration(waited)
        ),
        Some(Pending::Dropped { run, waited }) => format!(
            " so far: GitHub has left run {run} queued without a job for {}",
            workspace::duration(waited)
        ),
    }
}
/// Each job of `run` that failed, with the end of what its failed step wrote.
fn report(root: &Path, run: &Run, runner: &dyn Runner) {
    let others = run
        .failed
        .iter()
        .any(|job| job.name != crate::merge::REQUIRED);
    for job in &run.failed {
        if job.name == crate::merge::REQUIRED && others {
            println!("FAIL {}: it fails because the jobs above did", job.name);
            continue;
        }
        println!("FAIL {} on {}", job.title(), short(&run.head));
        let failed = job.lines(&log(root, job.id, runner));
        for line in &failed[failed.len().saturating_sub(LINES)..] {
            println!("    {line}");
        }
    }
}

#[cfg(test)]
mod tests;
