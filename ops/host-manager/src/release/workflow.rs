use super::{Release, all_releases, latest_version, say};
use crate::{
    REPOSITORY, Result, artifact, io,
    releases::{self, Provenance},
    require,
};
use serde_json::Value;
use std::{fs, path::Path, time::Duration};

/// How long a release waits for a run of its commit's checks to end.
const RUN_ENDS: u64 = 1800;
/// How long GitHub takes to list a run it was just asked for, at most.
const RUN_APPEARS: u64 = 300;
/// How long main's run of a commit stands for its dependencies' audit: advisories come out by
/// the day, not by the commit. A release past it runs its own checks, which audit again.
const AUDIT_LASTS: f64 = 24.0 * 60.0 * 60.0;

/// The name the checks publish the build of `commit` under.
fn build_name(commit: &str) -> String {
    format!("dispatch-main-{commit}")
}
/// Refuses `run` once it ended without passing.
fn unfailed(run: &Value) -> Result<()> {
    require(
        run["status"] != "completed" || releases::passed(run),
        &format!(
            "Checks ended with {}: {}. Fix the cause and rerun.",
            io::text(run, "conclusion"),
            io::text(run, "html_url")
        ),
    )
}

impl Release<'_> {
    pub(super) fn git(&self, args: &[&str], cwd: Option<&Path>, timeout: u64) -> Result<String> {
        let mut command = vec!["git"];
        command.extend_from_slice(args);
        self.command(&command, cwd, timeout)
    }
    /// The newest published stable release before this one.
    pub(super) fn previous(&self) -> Result<Option<String>> {
        let listed: Vec<_> = all_releases(self.system)?
            .into_iter()
            .filter(|r| r["tag_name"] != self.tag)
            .collect();
        let latest = latest_version(&listed);
        Ok((latest != "0.0.0").then(|| format!("v{latest}")))
    }
    /// The commit `--commit` names, or main's head.
    pub(super) fn resolve(&self, requested: Option<&str>) -> Result<String> {
        self.git(
            &[
                "rev-parse",
                "--verify",
                &format!("{}^{{commit}}", requested.unwrap_or("origin/main")),
            ],
            None,
            120,
        )
    }
    /// The commit this release publishes: main's head, or the commit on main `--commit`
    /// names. A resumed release keeps its pin; `--commit` replaces it only while nothing
    /// has been prepared from it, such as after its full checks failed.
    pub(super) fn pin(&self, requested: Option<&str>) -> Result<String> {
        let mut journal = self.journal()?;
        let commit = match (&journal.commit, requested) {
            (Some(pinned), None) => pinned.clone(),
            (pinned, requested) => {
                let commit = self.resolve(requested)?;
                if let Some(pinned) = pinned
                    && *pinned != commit
                {
                    require(
                        !self.output.try_exists()?,
                        "The release is prepared from its pinned commit; resume without --commit",
                    )?;
                    say(format!("Replacing the unprepared release commit {pinned}"));
                }
                commit
            }
        };
        require(artifact::hex(&commit, 40), "Full release commit required")?;
        self.git(
            &["merge-base", "--is-ancestor", &commit, "origin/main"],
            None,
            120,
        )
        .map_err(|_| "The release commit must be on main")?;
        if journal.commit.as_ref() != Some(&commit) {
            if let Some(previous) = self.previous()? {
                let comparison =
                    io::github(self.system, &format!("compare/{previous}...{commit}"))?;
                require(
                    comparison["status"] == "ahead",
                    &format!("Main has nothing new since {previous}"),
                )?;
                let changes = self.changes_after(&previous, &commit)?;
                if !changes.is_empty() {
                    say(format!(
                        "Included changes:\n{}",
                        changes
                            .iter()
                            .map(|(number, title)| format!("- #{number} {title}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    ));
                }
            }
            journal.commit = Some(commit.clone());
            // The app's version is decided for the commit it's built from.
            journal.relay_version = None;
            self.save(&journal)?;
        }
        say(format!("Releasing main commit {commit}"));
        Ok(commit)
    }
    /// Whether `run` validated the whole suite on `commit`: its `platform` gate passed, which a
    /// partial manual run skips, and its `core` job passed, which a scoped run of the former
    /// workflow skipped, or was skipped for main's push run of the commit, which passed it.
    fn full_run(&self, run: &Value, commit: &str) -> Result<bool> {
        let jobs = io::github(
            self.system,
            &format!("actions/runs/{}/jobs?filter=latest&per_page=100", run["id"]),
        )?;
        let ended = |name: &str, conclusion: &str| {
            jobs["jobs"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|job| job["name"] == name && job["conclusion"] == conclusion)
        };
        Ok(ended("platform", "success")
            && (ended("core", "success")
                || (ended("core", "skipped") && self.tested(commit)?.is_some())))
    }
    /// Main's push run of the checks on exactly `commit`, if its newest passed: every suite ran
    /// on the commit there, so the release's own run skips those that test its source. One still
    /// going is awaited: Dev serves a commit once that run published its build, before its
    /// browser suite ends, and a release that follows at once would run every suite again.
    fn tested(&self, commit: &str) -> Result<Option<Value>> {
        Ok(self
            .ended(|| self.mains_run(commit))?
            .filter(releases::passed))
    }
    /// The run `newest` answers, asked again while it's still going, for `RUN_ENDS` at most.
    fn ended(&self, newest: impl Fn() -> Result<Option<Value>>) -> Result<Option<Value>> {
        let deadline = self.system.monotonic() + Duration::from_secs(RUN_ENDS);
        let mut announced = false;
        loop {
            let run = newest()?;
            match &run {
                Some(going)
                    if going["status"] != "completed" && self.system.monotonic() < deadline =>
                {
                    if !announced {
                        say(format!(
                            "Waiting for the commit's checks to end: {}",
                            io::text(going, "html_url")
                        ));
                        announced = true;
                    }
                    self.system.sleep(Duration::from_secs(10));
                }
                _ => return Ok(run),
            }
        }
    }
    /// Main's newest push run of the checks on exactly `commit`.
    fn mains_run(&self, commit: &str) -> Result<Option<Value>> {
        self.newest_run(commit, "push", "main")
    }
    /// The newest run of the checks dispatched on the release's temporary branch at exactly
    /// `commit`.
    fn dispatched_run(&self, commit: &str) -> Result<Option<Value>> {
        self.newest_run(commit, "workflow_dispatch", &self.checks_branch)
    }
    fn newest_run(&self, commit: &str, event: &str, branch: &str) -> Result<Option<Value>> {
        let runs = io::github(
            self.system,
            &format!(
                "actions/workflows/checks.yml/runs?event={event}&head_sha={commit}&per_page=100"
            ),
        )?;
        Ok(
            releases::latest_run(&runs["workflow_runs"], commit, event, Some(branch), false)
                .cloned(),
        )
    }
    /// Main's push run of `commit` and the build it published, which its browser suite may still
    /// be testing: `checked_source` awaits the run before the release publishes. None without
    /// one, or once its audit is too old.
    pub(super) fn mains_build(&self, commit: &str) -> Result<Option<(Value, Value)>> {
        let Some(run) = self.mains_run(commit)? else {
            return Ok(None);
        };
        if !self.audit_stands(&run)? {
            return Ok(None);
        }
        let build = releases::published_build(self.system, &run, &build_name(commit))?;
        Ok(build.map(|build| (run, build)))
    }
    /// Whether main's `run` began recently enough for its audit to stand. Running its failed jobs
    /// again leaves when it began, as it leaves an audit that passed.
    fn audit_stands(&self, run: &Value) -> Result<bool> {
        let began: jiff::Timestamp = io::text(run, "created_at").parse()?;
        Ok(self.system.now() - began.as_second() as f64 <= AUDIT_LASTS)
    }
    /// Whether what's prepared is main's build of its commit, and that run's audit no longer
    /// stands.
    pub(super) fn outdated(&self) -> Result<bool> {
        // Nothing prepared, or a preparation that changed, which preparing it again refuses.
        let Ok(prepared) = self.prepared(None) else {
            return Ok(false);
        };
        match self.mains_run(&prepared.commit)? {
            Some(run) if run["id"] == prepared.workflow_run => Ok(!self.audit_stands(&run)?),
            _ => Ok(false),
        }
    }
    /// The build of `commit` that `run`, which passed, published.
    pub(super) fn published(&self, run: &Value, commit: &str) -> Result<Value> {
        releases::build(self.system, run, &build_name(commit))?
            .ok_or_else(|| "Verified main artifact unavailable".into())
    }
    /// The run of the checks the prepared build came from, main's push run of its commit or the
    /// release's own, unless a newer one of its kind replaced it. Refused once it failed.
    pub(super) fn source_run(&self, prepared: &Provenance) -> Result<Value> {
        let prepares = |run: &Value| run["id"] == prepared.workflow_run;
        let run = match self.mains_run(&prepared.commit)?.filter(prepares) {
            Some(run) => run,
            None => self
                .dispatched_run(&prepared.commit)?
                .filter(prepares)
                .ok_or("The prepared build's run of the checks is no longer the commit's newest")?,
        };
        unfailed(&run)?;
        Ok(run)
    }
    /// The run of the checks the prepared build came from, once the whole of it passed on that
    /// very build, the commit still on main. One still going is awaited: a release of main's
    /// build prepares while its browser suite ends.
    pub(super) fn checked_source(&self, prepared: &Provenance) -> Result<Value> {
        self.on_main(&prepared.commit)?;
        let run = self
            .ended(|| self.source_run(prepared).map(Some))?
            .filter(releases::passed)
            .ok_or("Checks have not passed for the selected commit")?;
        require(
            run["event"] != "push" || self.audit_stands(&run)?,
            "Main's checks audited the commit over a day ago; publish it with no version named, \
             which prepares it again from checks of its own",
        )?;
        require(
            self.full_run(&run, &prepared.commit)?,
            "The build's checks skipped suites main's checks did not pass for the commit",
        )?;
        let build = self.published(&run, &prepared.commit)?;
        require(
            build["id"] == prepared.artifact_id && build["digest"] == prepared.artifact_digest,
            "The checks published another build of the commit since the release prepared its own",
        )?;
        Ok(run)
    }
    pub(super) fn on_main(&self, commit: &str) -> Result<()> {
        require(artifact::hex(commit, 40), "Full source commit required")?;
        let comparison = io::github(self.system, &format!("compare/{commit}...main"))?;
        require(
            matches!(comparison["status"].as_str(), Some("ahead" | "identical")),
            "Source must be merged into main",
        )
    }
    /// Requires the full suite on exactly `commit`, in the release's own run: dispatched on a
    /// temporary branch at the commit with `relay`, the app version it builds (empty to carry
    /// the last released app), and awaited, answering the run. Once main's push run of the commit
    /// passed, the release's run names it and builds, packs and checks the package alone. A rerun
    /// awaits the run already dispatched.
    pub(super) fn full_suite(&self, commit: &str, relay: &str) -> Result<Value> {
        let run = self.dispatch_full(commit, relay)?;
        say(format!("Checks passed: {}", io::text(&run, "html_url")));
        // The temporary branch only ever serves a dispatched run.
        self.remove_checks_branch()?;
        Ok(run)
    }
    fn dispatch_full(&self, commit: &str, relay: &str) -> Result<Value> {
        if self.dispatched_run(commit)?.is_none() {
            let tested = self.tested(commit)?;
            let relay = format!("relay-version={relay}");
            let reused = tested
                .as_ref()
                .map(|run| format!("tested-run={}", run["id"]));
            let mut command = vec![
                "gh",
                "workflow",
                "run",
                "checks.yml",
                "--repo",
                REPOSITORY,
                "--ref",
                &self.checks_branch,
                "-f",
                &relay,
            ];
            if let Some(reused) = &reused {
                command.extend(["-f", reused]);
            }
            say(match &tested {
                Some(run) => format!(
                    "Starting the release's checks, reusing the suites main's checks passed: {}",
                    io::text(run, "html_url")
                ),
                None => "Starting the release's checks".into(),
            });
            self.checks_branch_at(commit)?;
            self.command(&command, None, 120)?;
        }
        let deadline = self.system.monotonic() + Duration::from_secs(RUN_APPEARS);
        while self.dispatched_run(commit)?.is_none() {
            require(
                self.system.monotonic() < deadline,
                "GitHub hasn't started the release's checks; rerun to await them",
            )?;
            self.system.sleep(Duration::from_secs(10));
        }
        let run = self
            .ended(|| self.dispatched_run(commit))?
            .ok_or("The release's checks are gone")?;
        // A failure stays for inspection; rerunning its failed jobs lets this resume.
        unfailed(&run)?;
        require(
            releases::passed(&run),
            "Checks have not passed for the selected commit",
        )?;
        require(
            self.full_run(&run, commit)?,
            "The dispatched checks skipped suites main's checks did not pass for the commit",
        )?;
        Ok(run)
    }
    fn checks_ref(&self) -> Result<Option<String>> {
        let name = format!("refs/heads/{}", self.checks_branch);
        let refs = self.api(
            &format!("git/matching-refs/heads/{}", self.checks_branch),
            &[],
        )?;
        Ok(refs
            .as_array()
            .ok_or("Invalid branch refs")?
            .iter()
            .find(|r| r["ref"] == name)
            .map(|r| io::text(&r["object"], "sha")))
    }
    fn checks_branch_at(&self, commit: &str) -> Result<()> {
        match self.checks_ref()? {
            Some(sha) if sha == commit => {}
            Some(_) => {
                self.api(
                    &format!("git/refs/heads/{}", self.checks_branch),
                    &[
                        "--method",
                        "PATCH",
                        "-f",
                        &format!("sha={commit}"),
                        "-F",
                        "force=true",
                    ],
                )?;
            }
            None => {
                self.api(
                    "git/refs",
                    &[
                        "-f",
                        &format!("ref=refs/heads/{}", self.checks_branch),
                        "-f",
                        &format!("sha={commit}"),
                    ],
                )?;
            }
        }
        Ok(())
    }
    pub(super) fn remove_checks_branch(&self) -> Result<()> {
        if self.checks_ref()?.is_some() {
            self.delete(&format!("git/refs/heads/{}", self.checks_branch))?;
        }
        Ok(())
    }
    pub(super) fn clean(&self) -> Result<()> {
        self.remove_checks_branch()?;
        // Preserve custom notes and any edits made after their published copy.
        if self.notes == self.directory.join(format!("{}-notes.md", self.tag))
            && self.notes.try_exists()?
            && self.output.join("notes.md").try_exists()?
            && fs::read(&self.notes)? == fs::read(self.output.join("notes.md"))?
        {
            fs::remove_file(&self.notes)?;
        }
        Ok(())
    }
    /// Sets aside a release that was never published, so another can take its place. Its
    /// GitHub draft is deleted: a draft has no tag, and Production never sees one. Its prepared
    /// directory and journal, and its `notes` when asked, move to `superseded/` rather than
    /// being deleted.
    pub(super) fn supersede(&self, notes: bool) -> Result<()> {
        if let Some(release) = self.listed_release()? {
            require(
                release["draft"] == true,
                "A published release is never superseded",
            )?;
            self.delete(&format!("releases/{}", release["id"]))?;
        }
        self.remove_checks_branch()?;
        let pinned = self
            .journal()?
            .commit
            .map_or("unpinned".into(), |c| c[..8].to_owned());
        let superseded = self.directory.join("superseded");
        let mut target = superseded.join(format!("{}-{pinned}", self.tag));
        for n in 2.. {
            if !target.try_exists()? {
                break;
            }
            target = superseded.join(format!("{}-{pinned}-{n}", self.tag));
        }
        io::private_directory(&target)?;
        // Only the directory and journal mark a release unpublished, so they move last: a
        // run interrupted here leaves this release for the next one to set aside.
        let notes = notes.then(|| self.notes.clone());
        for path in notes
            .into_iter()
            .chain([self.output.clone(), self.journal_path()])
        {
            if path.try_exists()? {
                fs::rename(&path, target.join(path.file_name().ok_or("Invalid path")?))?;
            }
        }
        say(format!(
            "Set aside the unpublished {} in {}",
            self.tag,
            target.display()
        ));
        Ok(())
    }
}
