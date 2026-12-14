//! A change's review, pass by pass. `prepare` judges the change's tier and writes each pass's
//! brief, pinned to the pushed head: the whole change first, then only what changed since the
//! pass before, with a security review beside it only where that calls for one. The reviewers
//! read a checkout of that head made for them, so the change's own worktree is free meanwhile.
//! `take` removes it and starts the answers; `record` checks every finding is answered, pushes
//! the fixes and writes the PR body's Review line. Each pass keeps its files in the checkout's
//! scratch folder, under `review/<pass>/`.
pub mod findings;
mod prepare;
mod record;
pub mod tier;

pub use prepare::{Prepare, prepare, ui};
pub use record::{Models, record, summary, take};

use crate::{Result, Runner, require, workspace};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tier::{Later, Tier};

/// Passes a review stops after, unless more were asked for.
pub const CAP: u32 = 3;

/// A pass as `prepare` pinned it.
#[derive(Serialize, Deserialize)]
pub struct Pass {
    pub pass: u32,
    pub head: String,
    pub base: String,
    /// The diff the pass reviews, as its brief gives it.
    #[serde(default)]
    pub diff: String,
    pub tier: Tier,
    pub reasons: Vec<String>,
    /// Whether the tier was asked for rather than judged: later passes keep it.
    #[serde(default)]
    pub asked: bool,
    /// Whether a security review runs beside it.
    pub security: bool,
}
/// A pass's answers as `record` found them, and the models that reviewed it.
#[derive(Serialize, Deserialize)]
pub struct Recorded {
    pub model: String,
    pub security_model: Option<String>,
    pub answers: Vec<Outcome>,
    /// The pushed head when it was recorded.
    #[serde(default)]
    pub head: String,
    /// Whether the review is done at that head: nothing left that needs another pass.
    #[serde(default)]
    pub done: bool,
}
#[derive(Serialize, Deserialize, Clone)]
pub struct Outcome {
    pub tag: String,
    pub what: String,
    pub answer: String,
    pub reason: String,
    pub security: bool,
}

/// The two reviews a pass may have: its files, and what they're called.
#[derive(Clone, Copy)]
enum Review {
    Bugs,
    Security,
}
impl Review {
    fn brief(self) -> &'static str {
        match self {
            Self::Bugs => "brief.md",
            Self::Security => "security-brief.md",
        }
    }
    fn template(self) -> &'static str {
        match self {
            Self::Bugs => "tooling/review/brief.md",
            Self::Security => "tooling/review/security.md",
        }
    }
    fn findings(self) -> &'static str {
        match self {
            Self::Bugs => "findings.md",
            Self::Security => "security-findings.md",
        }
    }
    fn answers(self) -> &'static str {
        match self {
            Self::Bugs => "answers.md",
            Self::Security => "security-answers.md",
        }
    }
}
fn reviews(pass: &Pass) -> Vec<Review> {
    match pass.security {
        true => vec![Review::Bugs, Review::Security],
        false => vec![Review::Bugs],
    }
}

/// The checkout's git, as it stands.
struct Checkout<'a> {
    root: &'a Path,
    runner: &'a dyn Runner,
}
impl Checkout<'_> {
    fn git(&self, args: &[&str]) -> Result<String> {
        workspace::git(self.runner, self.root, args)
    }
    fn head(&self) -> Result<String> {
        self.git(&["rev-parse", "HEAD"])
    }
    /// Removes the reviewers' checkout at `path`, its real one, if it is there, with whatever
    /// they left in it: never what a link on the way to it names.
    fn unread(&self, path: &Path) -> Result<()> {
        if fs::canonicalize(path).is_ok_and(|real| real == path) {
            let path = path.to_str().ok_or("A checkout path that isn't UTF-8")?;
            self.git(&["worktree", "remove", "--force", path])?;
        }
        Ok(())
    }
    /// The branch and its head, with nothing uncommitted.
    fn committed(&self) -> Result<(String, String)> {
        let branch = self.git(&["branch", "--show-current"])?;
        require(
            !branch.is_empty() && branch != "main",
            "Review a change's own branch, not main.",
        )?;
        require(
            self.git(&["status", "--porcelain"])?.is_empty(),
            "Commit the change first: a review reads what is committed.",
        )?;
        Ok((branch, self.head()?))
    }
    /// The branch, committed and pushed as it is: what a reviewer is pinned to.
    fn pushed(&self) -> Result<(String, String)> {
        let (branch, head) = self.committed()?;
        let remote = self
            .git(&[
                "rev-parse",
                "--verify",
                "-q",
                &format!("refs/remotes/origin/{branch}"),
            ])
            .unwrap_or_default();
        require(
            remote == head,
            "Push it first with `dispatchdev pr`: a review reads the PR's head.",
        )?;
        Ok((branch, head))
    }
    /// Where `rev` left `main`, and the files it changes against it.
    fn against_main(&self, rev: &str) -> Result<(String, Vec<tier::Changed>)> {
        let main = self.git(&["merge-base", "origin/main", rev])?;
        let changed = self.changed(&format!("{main}..{rev}"))?;
        Ok((main, changed))
    }
    /// The files that differ across `range`.
    fn changed(&self, range: &str) -> Result<Vec<tier::Changed>> {
        Ok(tier::numstat(&self.git(&[
            "diff",
            "--numstat",
            "--no-renames",
            "-z",
            range,
        ])?))
    }
    /// Whether `main` was merged in between `reviewed` and `head`.
    fn main_merged(&self, reviewed: &str, head: &str) -> Result<bool> {
        let left = |rev| self.git(&["merge-base", "origin/main", rev]);
        Ok(left(reviewed)? != left(head)?)
    }
    /// The files the branch itself changed from `reviewed` to `head`: those that differ, or once
    /// `main` was merged in since, those its own commits changed (`COMMITS`). None when one of
    /// those commits merges more than two parents: git shows nothing of what such a merge holds
    /// of its own, so nothing can be told from them.
    fn since(&self, reviewed: &str, head: &str) -> Result<Option<Vec<tier::Changed>>> {
        let range = format!("{reviewed}..{head}");
        if !self.main_merged(reviewed, head)? {
            return Ok(Some(self.changed(&range)?));
        }
        if !self
            .git(&["rev-list", "--min-parents=3", &range, NOT_MAIN])?
            .is_empty()
        {
            return Ok(None);
        }
        let mut args = COMMITS.to_vec();
        args.extend([
            "--format=",
            "--numstat",
            "--no-renames",
            "-z",
            &range,
            NOT_MAIN,
        ]);
        Ok(Some(tier::numstat(&self.git(&args)?)))
    }
}

/// How git lists a branch's own commits over a range that holds a merge of `main`, each with
/// what it changed itself: a merge's is what it holds beyond what git merges unaided. So `main`
/// merged in shows nothing, a merge edited by hand shows the edit, and undoing what `main`
/// brought shows as the commit that did, where the difference across the range would show
/// `main`'s changes and hide that one.
const COMMITS: [&str; 3] = ["log", "--reverse", "--remerge-diff"];
/// Leaves `main`'s own commits out of them.
const NOT_MAIN: &str = "^origin/main";

/// What the commits from `reviewed` to `head` still need of the review that read `reviewed`, or
/// whose answers account for it: nothing for `main` merged in as git merges it unaided or for
/// documentation alone, a pass on the tests for tests alone, and a pass for the rest, as for
/// what can't be told.
pub fn later(root: &Path, reviewed: &str, head: &str, runner: &dyn Runner) -> Result<Later> {
    if reviewed == head {
        return Ok(Later::Nothing);
    }
    Ok(match (Checkout { root, runner }).since(reviewed, head)? {
        Some(since) => tier::later(&since),
        None => Later::Pass,
    })
}

/// The checkout's branch and head, committed and pushed as they are.
pub fn pushed(root: &Path, runner: &dyn Runner) -> Result<(String, String)> {
    Checkout { root, runner }.pushed()
}

/// Where a change's review stands, by its latest pass.
#[derive(Debug, PartialEq, Eq)]
pub enum Progress {
    NotStarted,
    /// Its briefs are written; its reviewers haven't answered.
    Prepared(u32),
    /// Its reviewers answered; its findings aren't answered and recorded yet.
    Answering(u32),
    Recorded {
        pass: u32,
        done: bool,
        head: String,
    },
}
pub fn progress(root: &Path) -> Result<Progress> {
    let mut latest = 0;
    while folder(root, latest + 1)?.join("pass.json").exists() {
        latest += 1;
    }
    if latest == 0 {
        return Ok(Progress::NotStarted);
    }
    let dir = folder(root, latest)?;
    if let Some(recorded) = read_json::<Recorded>(&dir.join("record.json"))? {
        return Ok(Progress::Recorded {
            pass: latest,
            done: recorded.done,
            head: recorded.head,
        });
    }
    Ok(match dir.join(Review::Bugs.findings()).exists() {
        true => Progress::Answering(latest),
        false => Progress::Prepared(latest),
    })
}
/// The Pre-existing and Out of scope findings of every recorded pass, for the merge message.
pub fn left(root: &Path) -> Result<Vec<Outcome>> {
    let mut left = vec![];
    let mut n = 1;
    while let Some(recorded) = read_json::<Recorded>(&folder(root, n)?.join("record.json"))? {
        left.extend(
            recorded
                .answers
                .into_iter()
                .filter(|outcome| matches!(outcome.tag.as_str(), "Pre-existing" | "Out of scope")),
        );
        n += 1;
    }
    Ok(left)
}
/// The tier the change's paths give it now.
pub fn judged(root: &Path, runner: &dyn Runner) -> Result<tier::Judged> {
    let (_, changed) = Checkout { root, runner }.against_main("HEAD")?;
    Ok(tier::judge(&changed))
}

/// The folder of pass `pass`.
fn folder(root: &Path, pass: u32) -> Result<PathBuf> {
    Ok(workspace::checkout_scratch(root)?
        .join("review")
        .join(pass.to_string()))
}
/// The reviewers' own checkout of a pass's head, in the pass's folder `dir`: a worktree of the
/// clone on no branch, with nothing installed or built.
fn reading(dir: &Path) -> PathBuf {
    dir.join("checkout")
}
/// Removes the reviewers' checkouts left in the scratch folder `scratch` of a change of the
/// clone at `clone`: those of passes `take` never reached. Only a folder that is there itself
/// goes, never what a link in its place names.
pub fn discard(clone: &Path, scratch: &Path, runner: &dyn Runner) -> Result<()> {
    let Ok(passes) = fs::canonicalize(scratch).map(|scratch| scratch.join("review")) else {
        return Ok(());
    };
    let Ok(folders) = fs::read_dir(&passes) else {
        return Ok(());
    };
    let git = Checkout {
        root: clone,
        runner,
    };
    for folder in folders {
        git.unread(&reading(&passes.join(folder?.file_name())))?;
    }
    Ok(())
}
/// Reconnects the reviewers' checkouts in the scratch folder `scratch` to their clone, once the
/// folder moved: git keeps where each is, and `take` and `finish` remove them through it.
pub fn reconnect(scratch: &Path, runner: &dyn Runner) -> Result<()> {
    let Ok(folders) = fs::read_dir(scratch.join("review")) else {
        return Ok(());
    };
    for folder in folders {
        let root = reading(&folder?.path());
        if root.join(".git").is_file() {
            Checkout {
                root: &root,
                runner,
            }
            .git(&["worktree", "repair"])?;
        }
    }
    Ok(())
}
fn read_json<T: for<'a> Deserialize<'a>>(path: &Path) -> Result<Option<T>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(serde_json::from_str(&text)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
fn pinned(root: &Path, pass: u32) -> Result<Pass> {
    read_json(&folder(root, pass)?.join("pass.json"))?.ok_or_else(|| {
        format!("Pass {pass} isn't prepared: `dispatchdev review prepare --pass {pass}`.").into()
    })
}

#[cfg(test)]
mod tests;
