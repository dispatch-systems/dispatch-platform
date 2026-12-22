//! `dispatchdev landed`: how `main`'s own run of a merged change ended.
use super::{gh, latest, report};
use crate::{Result, Runner, github, merge::short, workspace};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs,
    io::Write,
    path::Path,
    time::{Duration, Instant},
};

/// How long `landed` waits for `main`'s run of a merge to end: a run takes five to thirteen
/// minutes, and a command in the background is cut off at thirty, so it stops on its own well
/// before, saying to run it again. How often it asks GitHub meanwhile, and how often it says
/// how the run is getting on.
pub(super) const LANDS: Duration = Duration::from_secs(25 * 60);
const ASKS: Duration = Duration::from_secs(20);
const PROGRESS: Duration = Duration::from_secs(2 * 60);

/// What `landed` leaves in the change's scratch folder once `main`'s run of its merge ended, so
/// `owed` tells a merge whose run is yet to be waited for from one ready to finish.
pub const LANDED: &str = "landed.json";
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Landed {
    /// The commit the PR merged as.
    pub commit: String,
    /// `main`'s run of the checks on it.
    pub run: u64,
    pub result: Outcome,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    Passed,
    Failed,
}
/// What `landed` last left for the change named `name`, if anything, in its scratch folder as it
/// is now.
pub fn landing(name: &str) -> Result<Option<Landed>> {
    match fs::read_to_string(workspace::current_scratch(name)?.join(LANDED)) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// `dispatchdev landed`: `main`'s run of the checks on the commit the branch's PR merged as,
/// waited for to its end, and an error when it failed. Whoever merged a change answers for that
/// run: once a later merge's passes, nothing else reads it. While it waits it says how the run
/// is getting on every `PROGRESS` on `out`, waits on through GitHub not answering, and stops
/// after `LANDS`, saying to run it again.
pub fn landed(root: &Path, runner: &dyn Runner, out: &mut dyn Write) -> Result<()> {
    // Every call to GitHub, its tries and what it reports of a failed run included, is held to
    // the same limit, so a slow GitHub can't keep it past it.
    github::within(runner.now() + LANDS, || land(root, runner, out))
}
fn land(root: &Path, runner: &dyn Runner, out: &mut dyn Write) -> Result<()> {
    let branch = workspace::text(runner, &["git", "branch", "--show-current"], Some(root))?;
    let mut wait = Wait {
        runner,
        out,
        started: runner.now(),
        said: Duration::ZERO,
        last: None,
    };
    let (commit, number) = loop {
        match merged(root, &branch, runner) {
            Ok(Some(found)) => break found,
            Ok(None) => {
                return Err(
                    format!("{branch} has no merged PR: `dispatchdev merge` merges it.").into(),
                );
            }
            Err(error) => wait.through(error, &format!("{branch}'s merge"))?,
        }
    };
    let merge = format!("{}, the commit #{number} merged as", short(&commit));
    writeln!(
        wait.out,
        "Waiting up to {} for main's run of the checks on {merge}.",
        workspace::duration(LANDS)
    )?;
    let run = loop {
        match latest(root, "main", "push", Some(&commit), false, runner) {
            Ok(Some(run)) if run.done => break run,
            Ok(Some(run)) => wait.pause(&merge, &format!("run {} is {}", run.id, run.status))?,
            Ok(None) => wait.pause(&merge, "it hasn't started")?,
            Err(error) => wait.through(error, &merge)?,
        }
    };
    let landed = Landed {
        commit: commit.to_owned(),
        run: run.id,
        result: match run.conclusion.as_str() {
            "success" => Outcome::Passed,
            _ => Outcome::Failed,
        },
    };
    workspace::write_private(
        &workspace::checkout_scratch(root)?.join(LANDED),
        &serde_json::to_string(&landed)?,
    )?;
    if landed.result == Outcome::Passed {
        println!("main's checks passed on {merge}.");
        return Ok(());
    }
    report(root, &run, runner);
    println!(
        "{}",
        workspace::next(&[format!(
            "The merge is yours until this run passes: a flake unrelated to it runs again once, \
             {}, then `dispatchdev landed` again; what it broke is fixed at once in its own PR \
             off main, merged with no review",
            run.rerun()
        )])
    );
    Err(format!("main's checks ended in {} on {merge}.", run.conclusion).into())
}
/// The commit `branch`'s merged PR merged as, and its number; none when it has none.
fn merged(root: &Path, branch: &str, runner: &dyn Runner) -> Result<Option<(String, u64)>> {
    let merged: Vec<Value> = serde_json::from_str(&gh(
        root,
        &[
            "pr",
            "list",
            "--head",
            branch,
            "--state",
            "merged",
            "--limit",
            "1",
            "--json",
            "number,mergeCommit",
        ],
        runner,
    )?)?;
    let Some(pull) = merged.first() else {
        return Ok(None);
    };
    let commit = pull["mergeCommit"]["oid"]
        .as_str()
        .ok_or("A merged PR without its commit")?;
    let number = pull["number"].as_u64().ok_or("A PR without a number")?;
    Ok(Some((commit.to_owned(), number)))
}
/// `landed`'s wait: when it started, by the runner's clock, and how long into it it last said
/// how the run is getting on.
struct Wait<'a> {
    runner: &'a dyn Runner,
    out: &'a mut dyn Write,
    started: Instant,
    said: Duration,
    /// How the run was last found, which the wait ends on if GitHub's time ran out first.
    last: Option<String>,
}
impl Wait<'_> {
    /// Waits to ask again, having found the run of `merge` as `now` says: once every
    /// `PROGRESS` it says so, and after `LANDS` it stops, saying to run `landed` again.
    fn pause(&mut self, merge: &str, now: &str) -> Result<()> {
        self.last = Some(now.to_owned());
        let waited = self.runner.now().saturating_duration_since(self.started);
        if waited >= LANDS {
            return Err(format!(
                "main's run of the checks on {merge} hasn't ended after {} ({now}): `dispatchdev \
                 landed` again waits on, or look at the run on GitHub.",
                workspace::duration(LANDS)
            )
            .into());
        }
        if waited >= self.said + PROGRESS {
            writeln!(
                self.out,
                "Still waiting for main's run of the checks on {merge}, {} so far: {now}.",
                workspace::duration(waited)
            )?;
            self.said = waited;
        }
        self.runner.pause(ASKS);
        Ok(())
    }
    /// Waits on through `error` when it is GitHub not answering, which passes; any other is
    /// the wait's.
    fn through(
        &mut self,
        error: Box<dyn std::error::Error + Send + Sync>,
        merge: &str,
    ) -> Result<()> {
        if !error.is::<github::Unreachable>() {
            return Err(error);
        }
        // A call cut short by the limit itself says nothing new of the run.
        let waited = self.runner.now().saturating_duration_since(self.started);
        if waited >= LANDS
            && let Some(last) = self.last.clone()
        {
            return self.pause(merge, &last);
        }
        self.pause(merge, &format!("GitHub didn't answer: {error}"))
    }
}
