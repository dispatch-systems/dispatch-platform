const DEV: &str = "https://dev.dispatch.test";
const PRODUCTION: &str = "https://dispatch.test";
const RUNNING: &str = "the host tool the release runs as";
use super::*;
use crate::{
    io::{Native, Response},
    releases::Provenance,
};
use fs2::FileExt;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs::OpenOptions,
    io::{Cursor, Write},
    os::unix::fs::{PermissionsExt, symlink},
};

mod assets;
mod backup;
mod dry_run;
mod local;
mod notes;
mod origins;
mod production;
mod rehearsal;
mod relay;
mod release;
mod workflow;

const WORKFLOW: &str = ".github/workflows/checks.yml";
/// When a release starts, on its clock, and main's run of its commit did.
const NOW: i64 = 1_794_326_400;
/// GitHub's IDs of the builds main's run of the commit published, and the release's own.
const MAINS: u64 = 30;
const OWN: u64 = 31;
/// Where Production puts the backup made for the release.
const BACKED_UP: &str = "/srv/dispatch/backups/2026-10-14-091500-before-v1.0.0";

// Only remote services, smoke execution and time are faked. Release directories,
// manifests, tar/ZIP packages, Git history and journal durability use real I/O.
struct Fake {
    calls: RefCell<Vec<Vec<String>>>,
    listed: RefCell<Vec<Value>>,
    /// The release GitHub calls the latest, none before any.
    latest: RefCell<Option<Value>>,
    runs: RefCell<Value>,
    /// What main's run, still going, comes to while the release waits on it.
    ending: RefCell<Option<Value>>,
    /// The builds the checks published, by GitHub's ID of each: its record and its bytes.
    builds: RefCell<BTreeMap<u64, (Value, Vec<u8>)>>,
    commit: String,
    /// The digest of that build stamped with the release's version, which Production reports.
    digest: RefCell<String>,
    /// The digest of v0.9.0's runtime, which Production runs until the release installs.
    running: RefCell<String>,
    failure: RefCell<Option<String>>,
    elapsed: Cell<Duration>,
    unhealthy: Cell<bool>,
    health_error: Cell<bool>,
    /// The commit Dev reports serving, and the runtime.
    dev: RefCell<String>,
    dev_release: RefCell<String>,
    /// Files published releases attach, by their download address.
    attached: RefCell<BTreeMap<String, Vec<u8>>>,
    /// The PRs GitHub serves, their title and body, by number.
    pulls: RefCell<BTreeMap<u64, Value>>,
    asset_error: Cell<bool>,
    wrong_tag: Cell<bool>,
    hide_release_once: Cell<bool>,
    comparison: RefCell<String>,
    /// Runs that skipped the core suite: a dispatched run naming main's run of its commit, or
    /// one that validated less than the full suite.
    partial: RefCell<BTreeSet<u64>>,
    /// Where each temporary checks branch points on GitHub, by name.
    branches: RefCell<BTreeMap<String, String>>,
    /// The conclusion a dispatched run reaches.
    dispatched: Cell<&'static str>,
    /// Whether every database in the synthetic Dev copy checks out.
    restorable: Cell<bool>,
    snapshot: PathBuf,
    host: RefCell<String>,
    copy_control: RefCell<Value>,
    /// What the release's backend reports of starting a copy of Production's backup, and what
    /// the one Production runs, v0.9.0, reports of starting on it afterwards.
    rehearsal: RefCell<Value>,
    rollback: RefCell<Value>,
    /// What Production reports of itself before a release publishes.
    production: RefCell<Value>,
    /// When, on the release's clock, the collections Production reports running finish.
    collections_end: Cell<Option<Duration>>,
    /// The Slack app manifest Production makes before the release installs, and after.
    slack: RefCell<(Value, Value)>,
    /// What Production's service logs from the day before the release on.
    log: RefCell<Vec<Value>>,
    /// When, on the release's clock, the service that runs the release started again.
    restarted: Cell<Option<Duration>>,
    /// Whether, at a second of the release's clock, asking Production over ssh when its service
    /// started fails, and asking its health, and after how many seconds.
    untold: Cell<fn(u64) -> Option<u64>>,
    outage: Cell<fn(u64) -> Option<u64>>,
    /// How many seconds asking when its service started takes otherwise.
    telling: Cell<u64>,
    /// The runtime Dev's updater installed, which Dev's service reports to it.
    dev_runtime: RefCell<String>,
    /// The host tool the release runs as.
    exe: PathBuf,
    /// The program and arguments the release handed itself over to.
    handover: RefCell<Vec<String>>,
}
impl Fake {
    /// What Production's health reports: v0.9.0, until the release it finds published installs.
    fn production_health(&self) -> Value {
        let published = self
            .listed
            .borrow()
            .iter()
            .any(|r| r["tag_name"] == "v1.0.0" && r["draft"] == false);
        let (version, runtime) = if published && !self.unhealthy.get() {
            ("1.0.0", &self.digest)
        } else {
            ("0.9.0", &self.running)
        };
        json!({"status":"ready","environment":"production","release":*runtime.borrow(),
            "source":{"version":version}})
    }
    fn fail(&self, point: &str) {
        self.failure.replace(Some(point.into()));
    }
    fn maybe_fail(&self, point: &str) -> Result<()> {
        if self.failure.borrow().as_deref() == Some(point) {
            self.failure.replace(None);
            return Err(format!("Injected {point} interruption").into());
        }
        Ok(())
    }
    /// Fails when `failing` says so, once the seconds it says passed.
    fn fails(&self, failing: &Cell<fn(u64) -> Option<u64>>) -> Result<()> {
        let now = self.elapsed.get();
        if let Some(after) = failing.get()(now.as_secs()) {
            self.elapsed.set(now + Duration::from_secs(after));
            return Err("timed out".into());
        }
        Ok(())
    }
    /// Runs `script` as Production would, on files and commands that stand for its own.
    fn run_there(&self, script: &str) -> Result<Vec<u8>> {
        let home = self.snapshot.with_file_name("production");
        let public = home.join("dispatch-platform/public");
        let log: Vec<_> = self.log.borrow().iter().map(Value::to_string).collect();
        for (file, content) in [
            (
                public.join("config/platform.env"),
                fs::read_to_string(self.snapshot.join("config/platform.env"))?,
            ),
            (
                public.join("live/services/rust/dispatch-backend"),
                format!(
                    "#!/bin/sh\ntest \"$1\" = slack-manifest && echo '{}'\n",
                    self.slack.borrow().1
                ),
            ),
            (home.join("log"), log.join("\n") + "\nnot an event\n"),
            (
                home.join("bin/journalctl"),
                "#!/bin/sh\ncat \"$HOME/log\"\n".into(),
            ),
        ] {
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(&file, content)?;
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700))?;
        }
        let path = format!("PATH={}:/usr/bin:/bin", home.join("bin").display());
        let home = format!("HOME={}", home.display());
        Native.command(&["env", &home, &path, "sh", "-c", script], None, 30, None)
    }
    fn has_call(&self, words: &[&str]) -> bool {
        self.calls.borrow().iter().any(|c| {
            c.windows(words.len())
                .any(|s| s.iter().map(String::as_str).eq(words.iter().copied()))
        })
    }
    fn count(&self, words: &[&str]) -> usize {
        self.calls
            .borrow()
            .iter()
            .filter(|c| {
                c.iter()
                    .map(String::as_str)
                    .take(words.len())
                    .eq(words.iter().copied())
            })
            .count()
    }
}
impl System for Fake {
    fn release_staging(&self) -> PathBuf {
        self.snapshot.with_file_name("dev-verification")
    }
    fn available_space(&self, _path: &Path) -> Result<u64> {
        Ok(self.copy_control.borrow()["freeBytes"]
            .as_u64()
            .unwrap_or(24u64 * 1024 * 1024 * 1024))
    }
    fn download(
        &self,
        args: &[&str],
        cwd: Option<&Path>,
        timeout: u64,
        output: &Path,
        limit: u64,
    ) -> Result<Vec<u8>> {
        let result = self.command(args, cwd, timeout, Some(output))?;
        require(output.metadata()?.len() <= limit, "Download is too large")?;
        Ok(result)
    }
    fn command(
        &self,
        args: &[&str],
        cwd: Option<&Path>,
        timeout: u64,
        output: Option<&Path>,
    ) -> Result<Vec<u8>> {
        self.calls
            .borrow_mut()
            .push(args.iter().map(|s| s.to_string()).collect());
        let field = |name: &str| {
            args.iter()
                .find_map(|a| a.strip_prefix(&format!("{name}=")))
                .unwrap_or("")
                .to_owned()
        };
        if args.starts_with(&["gh", "api", "graphql"]) {
            require(
                format!("{}/{}", field("owner"), field("name")) == REPOSITORY,
                "Wrong repository",
            )?;
            let asked = regex::Regex::new(r"(\w+): pullRequest\(number: (\d+)\)")?;
            let mut repository = serde_json::Map::new();
            for pull in asked.captures_iter(&field("query")) {
                let number: u64 = pull[2].parse()?;
                // GitHub fails the whole query when one number isn't a PR it has.
                let served = self.pulls.borrow().get(&number).cloned().ok_or(format!(
                    "gh: Could not resolve to a PullRequest with the number of {number}."
                ))?;
                repository.insert(pull[1].into(), served);
            }
            return Ok(serde_json::to_vec(
                &json!({"data":{"repository":repository}}),
            )?);
        }
        let value = if args[0] == "gh" && args[1] == "api" {
            let endpoint = args[2]
                .strip_prefix(&format!("repos/{REPOSITORY}/"))
                .ok_or("Wrong repository")?;
            if endpoint == "releases?per_page=100" {
                if !self.listed.borrow().is_empty() && self.hide_release_once.replace(false) {
                    json!([[]])
                } else {
                    json!([self.listed.borrow().clone()])
                }
            } else if endpoint == "releases/latest" {
                self.latest
                    .borrow()
                    .clone()
                    .ok_or("gh failed: gh: Not Found (HTTP 404)")?
            } else if endpoint.starts_with("actions/workflows/") {
                json!({"workflow_runs":self.runs.borrow().clone()})
            } else if endpoint.starts_with("compare/") {
                json!({"status":*self.comparison.borrow()})
            } else if let Some(run) = endpoint
                .strip_prefix("actions/runs/")
                .and_then(|s| s.strip_suffix("/artifacts?per_page=100"))
            {
                // Every full run publishes its build.
                let build = if run == "5" { MAINS } else { OWN };
                json!({"artifacts":[self.builds.borrow()[&build].0]})
            } else if let Some(build) = endpoint
                .strip_prefix("actions/artifacts/")
                .and_then(|s| s.strip_suffix("/zip"))
            {
                fs::write(
                    output.ok_or("Expected download file")?,
                    &self.builds.borrow()[&build.parse()?].1,
                )?;
                self.maybe_fail("download")?;
                return Ok(vec![]);
            } else if let Some((run, _)) = endpoint
                .strip_prefix("actions/runs/")
                .and_then(|s| s.split_once("/jobs?"))
            {
                let partial = self.partial.borrow().contains(&run.parse()?);
                json!({"jobs":[{"name":"build","conclusion":"success"},
                    {"name":"publish","conclusion":"success"},
                    {"name":"platform","conclusion":"success"},
                    {"name":"core","conclusion":if partial { "skipped" } else { "success" }}]})
            } else if endpoint.starts_with("git/matching-refs/tags/") {
                if self.listed.borrow().iter().any(|r| r["draft"] == false) || self.wrong_tag.get()
                {
                    json!([{"ref":"refs/tags/v1.0.0","object":{"type":"commit","sha":if self.wrong_tag.get() { "b".repeat(40) } else { self.commit.clone() }}}])
                } else {
                    json!([])
                }
            } else if let Some(prefix) = endpoint.strip_prefix("git/matching-refs/heads/") {
                // GitHub answers every branch whose name starts with the one asked for.
                let refs: Vec<_> = self
                    .branches
                    .borrow()
                    .iter()
                    .filter(|(name, _)| name.starts_with(prefix))
                    .map(|(name, sha)| {
                        json!({"ref":format!("refs/heads/{name}"),"object":{"type":"commit","sha":sha}})
                    })
                    .collect();
                json!(refs)
            } else if endpoint == "git/refs" {
                let reference = field("ref");
                let name = reference
                    .strip_prefix("refs/heads/")
                    .filter(|name| name.starts_with("release-checks/"))
                    .ok_or("Unexpected branch")?
                    .to_owned();
                require(
                    !self.branches.borrow().contains_key(&name),
                    "Reference already exists",
                )?;
                self.branches.borrow_mut().insert(name, field("sha"));
                json!({ "ref": reference })
            } else if let Some(name) = endpoint.strip_prefix("git/refs/heads/") {
                if args.contains(&"DELETE") {
                    self.branches
                        .borrow_mut()
                        .remove(name)
                        .ok_or("Reference does not exist")?;
                    return Ok(vec![]);
                }
                require(args.contains(&"PATCH"), "Unexpected branch update")?;
                self.branches.borrow_mut().insert(name.into(), field("sha"));
                json!({ "ref": format!("refs/heads/{name}") })
            } else if endpoint == "releases/9" && args.contains(&"DELETE") {
                self.listed.borrow_mut().retain(|r| r["id"] != 9);
                return Ok(vec![]);
            } else if endpoint == "releases/9" && args.contains(&"PATCH") {
                self.listed.borrow_mut()[0]["draft"] = json!(false);
                self.listed.borrow_mut()[0]["published_at"] = json!("2026-09-21T00:00:00Z");
                self.latest.replace(Some(self.listed.borrow()[0].clone()));
                self.maybe_fail("publication")?;
                self.listed.borrow()[0].clone()
            } else {
                return Err(format!("Unexpected API {endpoint}").into());
            }
        } else if args.starts_with(&["gh", "workflow", "run", "checks.yml"]) {
            let reference = args[args.iter().position(|s| *s == "--ref").unwrap() + 1];
            // The relay-production environment allows only a release's branches.
            require(
                reference.starts_with("release-checks/v"),
                "Unexpected dispatch",
            )?;
            let sha = self
                .branches
                .borrow()
                .get(reference)
                .cloned()
                .ok_or("No such ref")?;
            let mut runs = self.runs.borrow_mut();
            let runs = runs.as_array_mut().unwrap();
            let id = runs.iter().filter_map(|r| r["id"].as_u64()).max().unwrap() + 1;
            if !field("tested-run").is_empty() {
                self.partial.borrow_mut().insert(id);
            }
            runs.push(
                json!({"id":id,"run_attempt":1,"head_sha":sha,"event":"workflow_dispatch",
                "head_branch":reference,"status":"completed","conclusion":self.dispatched.get(),
                "path":WORKFLOW,"head_repository":{"full_name":REPOSITORY},
                "html_url":format!("https://example.invalid/run/{id}")}),
            );
            Value::Null
        } else if args.starts_with(&["gh", "attestation", "download"]) {
            let build = Path::new(args[3]);
            fs::write(
                cwd.ok_or("Attestation download directory required")?
                    .join(format!("sha256:{}.jsonl", artifact::file_hash(build)?)),
                b"synthetic signed attestation\n",
            )?;
            Value::Null
        } else if args.starts_with(&["gh", "attestation", "verify"]) {
            Value::Null
        } else if args.starts_with(&["gh", "release", "create"]) {
            self.listed.replace(vec![json!({"id":9,"tag_name":args[3],"draft":true,"prerelease":false,
                "target_commitish":self.commit,"html_url":"https://example.invalid/release","assets":[]})]);
            self.maybe_fail("create-draft")?;
            Value::Null
        } else if args.starts_with(&["gh", "release", "upload"]) {
            let path = Path::new(args.last().unwrap());
            let record = json!({"name":path.file_name().unwrap().to_str().unwrap(),"state":"uploaded",
                "size":path.metadata()?.len(),"digest":format!("sha256:{}",artifact::file_hash(path)?)});
            self.listed.borrow_mut()[0]["assets"]
                .as_array_mut()
                .unwrap()
                .push(record);
            self.maybe_fail("upload")?;
            Value::Null
        } else if args.starts_with(&["npm", "ci"]) {
            let bin = cwd.unwrap().join("node_modules/.bin");
            fs::create_dir_all(&bin)?;
            fs::write(bin.join("tsx"), "fake smoke")?;
            Value::Null
        } else if args[0].ends_with("/tsx") {
            self.maybe_fail("smoke")?;
            assert!(
                cwd.unwrap()
                    .join(".build/services/rust/dispatch-backend")
                    .is_file()
            );
            Value::Null
        } else if args.starts_with(&["git", "fetch"]) {
            Value::Null
        } else if args == ["/usr/bin/cat", "/proc/sys/kernel/hostname"] {
            return Ok(self.host.borrow().as_bytes().to_vec());
        } else if args[0] == "/usr/bin/bwrap" {
            self.maybe_fail("sandbox")?;
            if args.contains(&"/check.py") {
                let input = args
                    .windows(3)
                    .find(|c| c[0] == "--ro-bind" && c[2] == "/input")
                    .unwrap()[1];
                let mut control = self.copy_control.borrow().clone();
                control["reports"] = json!({"/runtime":*self.rehearsal.borrow(),
                    "/running":*self.rollback.borrow()});
                control["restorable"] = json!(self.restorable.get());
                fs::write(
                    Path::new(input).join("control.json"),
                    serde_json::to_vec(&control)?,
                )?;
            }
            let result = Native.command(args, cwd, timeout, output);
            if self.copy_control.borrow()["cleanupFail"] == true && args.contains(&"/check.py") {
                let input = args
                    .windows(3)
                    .find(|c| c[0] == "--ro-bind" && c[2] == "/input")
                    .unwrap()[1];
                fs::set_permissions(input, fs::Permissions::from_mode(0o500))?;
            }
            return result;
        } else if args[0] == "ssh" {
            // Production, by its backend's own words.
            let script = args.last().unwrap();
            assert!(!script.contains("upgrade-check") && !script.contains(" restore "));
            return Ok(if script.contains("os.walk") {
                return self.run_there(&script.replace(BACKED_UP, self.snapshot.to_str().unwrap()));
            } else if script.contains("exec tar -cf -") {
                self.maybe_fail("export")?;
                let file = fs::File::create(output.ok_or("Export needs a private file")?)?;
                let mut archive = tar::Builder::new(file);
                archive.follow_symlinks(false);
                let shape = io::text(&self.copy_control.borrow(), "archive");
                if !shape.is_empty() {
                    let mut header = tar::Header::new_gnu();
                    header.set_mode(0o600);
                    header.set_size(0);
                    header.set_path("extra")?;
                    if shape == "escape" {
                        header.as_mut_bytes()[..100].fill(0);
                        header.as_mut_bytes()[..9].copy_from_slice(b"../escape");
                    }
                    if shape == "large" {
                        header.set_size(super::local::INPUT_BYTES + 1);
                        header.set_cksum();
                        archive.get_mut().write_all(header.as_bytes())?;
                        return Ok(vec![]);
                    }
                    if shape == "duplicate" { header.set_entry_type(tar::EntryType::Directory); }
                    header.set_cksum();
                    archive.append(&header, Cursor::new([]))?;
                    if shape == "duplicate" { archive.append(&header, Cursor::new([]))?; }
                }
                archive.append_dir_all(".", &self.snapshot)?;
                archive.finish()?;
                return Ok(vec![]);
            } else if script.contains("dispatch-backend backup") {
                let path = self.snapshot.join("backup.json");
                let mut manifest = io::read_json(&path)?;
                manifest["createdAt"] = json!(jiff::Timestamp::from_second(self.now() as i64).unwrap().to_string());
                fs::write(path, serde_json::to_vec(&manifest)?)?;
                json!({"destination":BACKED_UP,"files":self.copy_control.borrow()["captureFiles"].as_u64().unwrap_or(12)}).to_string()
            } else if script.contains("production-update-failure.json") {
                if self.copy_control.borrow()["expireOnReady"] == true
                    && self.calls.borrow().iter().filter(|c| c[0] == "ssh" && c.last().unwrap().contains("production-update-failure.json")).count() == 2 {
                    self.elapsed.set(self.elapsed.get() + Duration::from_secs(6 * 3600 + 1));
                }
                if self.calls.borrow().iter().filter(|c| c[0] == "ssh" && c.last().unwrap().contains("production-update-failure.json")).count() == 2 {
                    if self.copy_control.borrow()["changeStartupOnReady"] == true {
                        fs::write(self.snapshot.join("config/platform.env"), "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=native\nCHANGED=1\n")?;
                    }
                    if self.copy_control.borrow()["updateOnReady"] == true {
                        self.running.replace("0".repeat(64));
                    }
                    if self.copy_control.borrow()["collectionsOnReady"] == true {
                        self.production.borrow_mut()["running"] = json!(1);
                    }
                }
                let mut report = self.production.borrow().clone();
                if self.collections_end.get().is_some_and(|end| self.elapsed.get() >= end) {
                    report["running"] = json!(0);
                }
                report["release"] = self.production_health()["release"].take();
                report["slackManifest"] = self.slack.borrow().0.clone();
                report["startupConfigSha256"] = json!(artifact::file_hash(&self.snapshot.join("config/platform.env")).ok());
                report.to_string()
            } else if script.contains(" --release 1.0.0") {
                self.maybe_fail("tell")?;
                assert_eq!(self.listed.borrow()[0]["draft"], false);
                return Ok(vec![]);
            } else if script.contains("journalctl") {
                self.maybe_fail("log")?;
                return self.run_there(script);
            } else {
                assert!(script.contains("ExecMainStartTimestamp"));
                self.fails(&self.untold)?;
                let restarted = self.restarted.get().filter(|at| self.elapsed.get() >= *at);
                self.elapsed
                    .set(self.elapsed.get() + Duration::from_secs(self.telling.get()));
                let started = NOW + restarted.unwrap_or_default().as_secs() as i64;
                format!("@{started} {}\n", self.now() as i64)
            }
            .into_bytes());
        } else if args[0] == "systemctl" {
            return Ok(vec![]);
        } else {
            return Native.command(args, cwd, timeout, output);
        };
        Ok(serde_json::to_vec(&value)?)
    }
    fn request(&self, url: &str, _head: bool, _follow: bool, _timeout: u64) -> Result<Response> {
        let (status, bytes) = if url == format!("{DEV}/api/health") {
            (
                200,
                serde_json::to_vec(&json!({"status":"ready","environment":"preview",
                "release":*self.dev_release.borrow(),
                "source":{"version":null,"commit":*self.dev.borrow()}}))?,
            )
        } else if url == "http://127.0.0.1:5180/api/health" {
            (
                200,
                serde_json::to_vec(&json!({"status":"ready","environment":"preview",
                "release":*self.dev_runtime.borrow()}))?,
            )
        } else if let Some(bytes) = self.attached.borrow().get(url) {
            if url.ends_with("/dispatch-platform-0.9.0.tar.gz") {
                if self.copy_control.borrow()["collectionsOnDownload"] == true {
                    self.production.borrow_mut()["running"] = json!(1);
                }
                if self.copy_control.borrow()["updateOnDownload"] == true {
                    self.running.replace("0".repeat(64));
                }
            }
            (200, bytes.clone())
        } else if url.ends_with("/api/health") {
            self.fails(&self.outage)?;
            if self.health_error.get() {
                return Err("network unavailable".into());
            }
            (200, serde_json::to_vec(&self.production_health())?)
        } else if url == format!("{PRODUCTION}/") {
            (
                200,
                br#"<script src="/assets/app.js"></script><link href="./assets/app.css">"#.to_vec(),
            )
        } else if url.starts_with(&format!("{PRODUCTION}/assets/")) {
            (
                if self.asset_error.get() { 503 } else { 200 },
                b"asset".to_vec(),
            )
        } else {
            return Err(format!("Unexpected URL {url}").into());
        };
        Ok(Response {
            status,
            location: None,
            body: Box::new(Cursor::new(bytes)),
        })
    }
    fn now(&self) -> f64 {
        NOW as f64 + self.elapsed.get().as_secs_f64()
    }
    fn monotonic(&self) -> Duration {
        self.elapsed.get()
    }
    fn sleep(&self, duration: Duration) {
        self.elapsed.set(self.elapsed.get() + duration);
        if let Some(conclusion) = self.ending.take() {
            let mut runs = self.runs.borrow_mut();
            runs[0]["status"] = json!("completed");
            runs[0]["conclusion"] = conclusion;
        }
    }
    fn current_exe(&self) -> Result<PathBuf> {
        Ok(self.exe.clone())
    }
    fn exec(&self, program: &Path, args: &[&str]) -> std::io::Error {
        let mut handover = vec![program.display().to_string()];
        handover.extend(args.iter().map(|s| s.to_string()));
        self.handover.replace(handover);
        std::io::Error::other("Handed over")
    }
}
fn git(root: &Path, args: &[&str]) -> String {
    String::from_utf8(
        Native
            .command(&[&["git"][..], args].concat(), Some(root), 30, None)
            .unwrap(),
    )
    .unwrap()
    .trim()
    .into()
}
/// Merges a PR's change into main through a merge commit.
fn merge_to_main(root: &Path, name: &str) -> String {
    merge_change(root, name, name)
}
/// Merges a PR named `name` that writes `path` into main through a merge commit.
fn merge_change(root: &Path, name: &str, path: &str) -> String {
    git(root, &["checkout", "-q", "-b", name, "main"]);
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, name).unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-m", name]);
    git(root, &["checkout", "-q", "main"]);
    git(
        root,
        &[
            "merge",
            "--no-ff",
            "-m",
            &format!("Merge pull request #8 from dispatch-systems/{name}"),
            "-m",
            name,
            name,
        ],
    );
    git(root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    git(root, &["rev-parse", "HEAD"])
}
/// Squash-merges a PR into main for each title, numbered from 1, in one `git fast-import`;
/// answers main's new head.
fn squash_merges(root: &Path, titles: &[String]) -> String {
    let mut stream = String::new();
    for (index, title) in titles.iter().enumerate() {
        let message = format!("{title} (#{})", index + 1);
        let parent = if index == 0 {
            "from refs/heads/main^0\n"
        } else {
            ""
        };
        stream.push_str(&format!(
            "commit refs/heads/main\ncommitter Test <test@dispatch.test> 0 +0000\ndata {}\n{message}\n{parent}\n",
            message.len()
        ));
    }
    let mut import = std::process::Command::new("git")
        .args(["fast-import", "--quiet"])
        .current_dir(root)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(stream.as_bytes())
        .unwrap();
    assert!(import.wait().unwrap().success());
    git(root, &["rev-parse", "main"])
}
/// Where DSP Dispatch: Relay's source is in a fixture's history.
#[derive(Clone, Copy, PartialEq)]
enum App {
    /// No `android/` at all.
    None,
    /// In `android/` from the first commit, which the released change leaves alone.
    Unchanged,
    /// In `android/` from the first commit, and changed by the released change.
    Changed,
    /// In `android/` from the first commit, where the released change edits only Markdown.
    Notes,
}
/// A build of DSP Dispatch: Relay: its entry in `relay.json`, and its APK's bytes.
struct Apk {
    entry: Value,
    bytes: Vec<u8>,
}
impl Apk {
    fn new(build: &str, version: &str, code: u64, commit: &str) -> Self {
        let bytes = format!("{build} apk {version}").into_bytes();
        Self {
            entry: json!({"version":version,"versionCode":code,"commit":commit,
                "asset":format!("dsp-dispatch-relay-{version}.apk"),
                "sha256":artifact::hash(&bytes),"size":bytes.len()}),
            bytes,
        }
    }
    /// Production's build of `version` at `commit`.
    fn production(version: &str, commit: &str) -> Self {
        Self::new("production", version, 3, commit)
    }
    fn asset(&self) -> String {
        io::text(&self.entry, "asset")
    }
}
struct Fixture {
    temp: tempfile::TempDir,
    root: PathBuf,
    system: Fake,
}
/// What the release's backend reports of a copy of Production's backup that started cleanly.
fn rehearsed() -> Value {
    json!({"root":"/srv/dispatch/dispatch-platform/tmp/dispatch-upgrade-check-x/root","databases":2,
        "migrations":{"dsp":1,"platform":1},"carryOverFailures":[],"errors":[],"stopped":null})
}
/// The backend's snapshot of its databases, with the migrations `dsp` has.
fn databases(dsp: &[&str]) -> String {
    let migrations: Vec<Value> = dsp
        .iter()
        .enumerate()
        .map(|(index, name)| json!([index + 1, name, "code"]))
        .collect();
    json!([{"name":"dsp","user_version":1,"cache_size":-512,"migrations":migrations,
        "owned":[["documents",1,"documents_shared_files","2f535ad4e09b9f2d"]]}])
    .to_string()
}
impl Fixture {
    fn snapshot(&self) {
        let root = &self.system.snapshot;
        fs::create_dir_all(root.join("data/platform")).unwrap();
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(
            root.join("config/platform.env"),
            "DISPATCH_ENVIRONMENT=production\nDISPATCH_PROVIDER_MODE=native\n",
        )
        .unwrap();
        Native.command(&["python3", "-c", "import sqlite3,sys; db=sqlite3.connect(sys.argv[1]); db.execute('CREATE TABLE sample(id INTEGER)'); db.commit()", root.join("data/platform/0.sqlite").to_str().unwrap()], None, 30, None).unwrap();
        for i in 1..4 {
            fs::copy(
                root.join("data/platform/0.sqlite"),
                root.join(format!("data/platform/{i}.sqlite")),
            )
            .unwrap();
        }
        for i in 4..11 {
            fs::write(root.join(format!("data/platform/{i}.txt")), "synthetic").unwrap();
        }
        fs::write(root.join("data/platform/platform.key"), [7u8; 32]).unwrap();
        self.snapshot_manifest();
    }
    fn snapshot_manifest(&self) {
        let root = &self.system.snapshot;
        let mut files = vec![];
        for entry in fs::read_dir(root.join("data/platform")).unwrap() {
            let path = entry.unwrap().path();
            files.push(json!({"path":path.strip_prefix(root).unwrap().to_str().unwrap(),
                "sha256":artifact::file_hash(&path).unwrap(),"size":path.metadata().unwrap().len()}));
        }
        fs::write(root.join("backup.json"), json!({"format":2,"createdAt":jiff::Timestamp::from_second(self.system.now() as i64).unwrap().to_string(),"files":files}).to_string()).unwrap();
    }
    fn new() -> Self {
        Self::merging(false, App::None)
    }
    /// The accepted change brings a migration.
    fn migrating() -> Self {
        Self::merging(true, App::None)
    }
    /// The repository has DSP Dispatch: Relay's source, `app` saying where.
    fn with_app(app: App) -> Self {
        Self::merging(false, app)
    }
    fn merging(migration: bool, app: App) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("live");
        fs::create_dir(&root).unwrap();
        git(&root, &["init", "-b", "main"]);
        git(&root, &["config", "user.name", "Test"]);
        git(&root, &["config", "user.email", "test@dispatch.test"]);
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap();
        fs::create_dir_all(root.join("tooling/ci")).unwrap();
        fs::copy(
            source.join("tooling/ci/test-plan.json"),
            root.join("tooling/ci/test-plan.json"),
        )
        .unwrap();
        let snapshot = root.join("app/tests/backend/snapshots/databases.json");
        fs::create_dir_all(snapshot.parent().unwrap()).unwrap();
        fs::write(&snapshot, databases(&["baseline"])).unwrap();
        if app != App::None {
            fs::create_dir_all(root.join("android/relay")).unwrap();
            fs::write(root.join("android/relay/build.gradle.kts"), "first").unwrap();
        }
        git(&root, &["add", "."]);
        git(&root, &["commit", "-m", "initial"]);
        if migration {
            fs::write(&snapshot, databases(&["baseline", "accounts"])).unwrap();
        }
        let commit = match app {
            App::Changed => merge_change(&root, "accepted", "android/relay/build.gradle.kts"),
            App::Notes => merge_change(&root, "accepted", "android/relay/README.md"),
            App::None | App::Unchanged => merge_to_main(&root, "accepted"),
        };
        let slack = json!({"display_information":{"name":"Dispatch"},
            "oauth_config":{"scopes":{"bot":["chat:write"]}}});
        let run = json!({"id":5,"run_attempt":1,"created_at":jiff::Timestamp::from_second(NOW).unwrap().to_string(),
            "head_sha":commit,"event":"push","head_branch":"main",
            "status":"completed","conclusion":"success","path":WORKFLOW,
            "head_repository":{"full_name":REPOSITORY},"html_url":"https://example.invalid/run/5"});
        let system = Fake {
            calls: RefCell::new(vec![]),
            listed: RefCell::new(vec![]),
            latest: RefCell::new(None),
            runs: RefCell::new(json!([run])),
            ending: RefCell::new(None),
            builds: RefCell::new(BTreeMap::new()),
            commit: commit.clone(),
            digest: RefCell::new(String::new()),
            running: RefCell::new(String::new()),
            failure: RefCell::new(None),
            elapsed: Cell::new(Duration::ZERO),
            unhealthy: Cell::new(false),
            health_error: Cell::new(false),
            dev: RefCell::new(commit),
            dev_release: RefCell::new(String::new()),
            attached: RefCell::new(BTreeMap::new()),
            pulls: RefCell::new(BTreeMap::new()),
            asset_error: Cell::new(false),
            wrong_tag: Cell::new(false),
            hide_release_once: Cell::new(false),
            comparison: RefCell::new("ahead".into()),
            partial: RefCell::new(BTreeSet::new()),
            branches: RefCell::new(BTreeMap::new()),
            dispatched: Cell::new("success"),
            restorable: Cell::new(true),
            snapshot: temp.path().join("snapshot"),
            host: RefCell::new("dispatch-dev".into()),
            copy_control: RefCell::new(json!({})),
            rehearsal: RefCell::new(rehearsed()),
            rollback: RefCell::new(rehearsed()),
            production: RefCell::new(json!({"failure":null,"gh":true,"service":"active",
                "timer":"active","health":"ready","free":50u64 << 30,"running":0})),
            collections_end: Cell::new(None),
            slack: RefCell::new((slack.clone(), slack)),
            log: RefCell::new(vec![]),
            restarted: Cell::new(None),
            untold: Cell::new(|_| None),
            outage: Cell::new(|_| None),
            telling: Cell::new(0),
            dev_runtime: RefCell::new(String::new()),
            exe: temp.path().join("dispatch-host"),
            handover: RefCell::new(vec![]),
        };
        let fixture = Self { temp, root, system };
        fixture.snapshot();
        fixture.build(None);
        fixture
    }
    /// Makes the build main's checks publish, which Dev runs, and the release's own alike: the
    /// runtime, with Dev's relay app packed and `production`, Production's, beside it. Answers
    /// what CI built: the version main's source names, before the release stamps its own.
    fn build(&self, production: Option<&Apk>) -> artifact::Manifest {
        self.publishes(OWN, production);
        self.publishes(MAINS, production)
    }
    /// Makes the build GitHub knows by `id`, main's or the release's own, as `build` does.
    fn publishes(&self, id: u64, production: Option<&Apk>) -> artifact::Manifest {
        let commit = &self.system.commit;
        let candidate = self.runtime(commit);
        let candidate = candidate.path();
        let packed = candidate.join("dashboard/relay");
        fs::create_dir_all(&packed).unwrap();
        let dev = Apk::new("dev", "0.0.1-dev.3", 3, commit);
        let mut apps = json!({ "dev": dev.entry });
        for apk in [Some(&dev), production].into_iter().flatten() {
            fs::write(packed.join(apk.asset()), &apk.bytes).unwrap();
        }
        if let Some(production) = production {
            apps["production"] = production.entry.clone();
        }
        fs::write(packed.join("relay.json"), apps.to_string()).unwrap();
        let built = artifact::write_manifest(candidate, "0.9.0").unwrap();
        let gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        tar.append_dir_all(".", candidate).unwrap();
        let archive = tar.into_inner().unwrap().finish().unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(
            "dispatch-dev.tar.gz",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&archive).unwrap();
        let download = zip.finish().unwrap().into_inner();
        // Production reports the digest of the build stamped with the release's version.
        self.system
            .digest
            .replace(artifact::stamp(candidate, commit, "1.0.0").unwrap().digest);
        if id == MAINS {
            self.system.dev_release.replace(built.digest.clone());
        }
        let record = json!({"id":id,"name":format!("dispatch-main-{commit}"),"expired":false,
            "size_in_bytes":download.len(),"digest":format!("sha256:{}",artifact::hash(&download))});
        self.system
            .builds
            .borrow_mut()
            .insert(id, (record, download));
        built
    }
    /// The files of a runtime built from `commit`.
    fn runtime(&self, commit: &str) -> tempfile::TempDir {
        let runtime = tempfile::tempdir_in(self.temp.path()).unwrap();
        for name in [
            "dashboard/index.html",
            "services/rust/dispatch-backend",
            "tooling/build-info.json",
        ] {
            let file = runtime.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(
                file,
                if name.ends_with(".json") {
                    json!({"commit":commit}).to_string()
                } else if name.ends_with("dispatch-backend") {
                    include_str!("fixture-backend.py").into()
                } else {
                    "fixture".into()
                },
            )
            .unwrap();
        }
        runtime
    }
    /// Main's run of the commit, which passed, is still going: its browser suite, after which
    /// it comes to `ending` while the release waits.
    fn mains_run_ends(&self, ending: &str) {
        let mut runs = self.system.runs.borrow_mut();
        runs[0]["status"] = json!("in_progress");
        runs[0]["conclusion"] = Value::Null;
        self.system.ending.replace(Some(json!(ending)));
    }
    /// A commit that changed the app since 0.0.1, the last released: its release runs its own
    /// checks, which build 0.0.2.
    fn with_a_new_app() -> Self {
        let fixture = Self::with_app(App::Changed);
        fixture.released(Some(&Apk::production("0.0.1", &fixture.previous())));
        fixture.build(Some(&Apk::production("0.0.2", &fixture.system.commit)));
        fixture
    }
    /// Publishes v0.9.0 at the commit before the release's, GitHub's latest release, attaching
    /// `app` as Production's relay app once it's given.
    fn released(&self, app: Option<&Apk>) {
        git(
            &self.root,
            &["tag", "v0.9.0", &format!("{}^1", self.system.commit)],
        );
        let release = self.published("v0.9.0", app);
        self.system.listed.replace(vec![release.clone()]);
        self.system.latest.replace(Some(release));
    }
    /// GitHub's record of the published release `tag`, attaching `app` as Production's relay
    /// app once it's given.
    fn published(&self, tag: &str, app: Option<&Apk>) -> Value {
        let mut files = vec![];
        if let Some(app) = app {
            let record = json!({ "production": app.entry }).to_string().into_bytes();
            files.push(("relay.json".to_owned(), record));
            files.push((app.asset(), app.bytes.clone()));
        }
        if tag == "v0.9.0" {
            files.push(("dispatch-platform-0.9.0.tar.gz".into(), self.running()));
        }
        let mut assets = vec![];
        for (name, bytes) in files {
            let url = format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}");
            assets.push(json!({"name":name,"state":"uploaded","size":bytes.len(),
                "digest":format!("sha256:{}",artifact::hash(&bytes)),"browser_download_url":url}));
            self.system.attached.borrow_mut().insert(url, bytes);
        }
        json!({"tag_name":tag,"draft":false,"prerelease":false,"assets":assets})
    }
    /// The archive of v0.9.0, the release Production runs.
    fn running(&self) -> Vec<u8> {
        let runtime = self.runtime(&self.previous());
        let manifest = artifact::write_manifest(runtime.path(), "0.9.0").unwrap();
        self.system.running.replace(manifest.digest);
        let folder = tempfile::tempdir_in(self.temp.path()).unwrap();
        let archive = folder.path().join("runtime.tar.gz");
        artifact::pack(runtime.path(), &archive).unwrap();
        fs::read(archive).unwrap()
    }
    /// The commit before the release's, which v0.9.0 released.
    fn previous(&self) -> String {
        git(&self.root, &["rev-parse", "main^1"])
    }
    fn release(&self) -> Release<'_> {
        let options = Options {
            stage: Stage::Publish,
            version: Some("1.0.0".into()),
            root: self.root.clone(),
            bump: "patch".into(),
            commit: None,
            notes: None,
            releases: None,
            origins: super::origins::Origins {
                dev: DEV.into(),
                production: PRODUCTION.into(),
            },
            backup: false,
            after: None,
        };
        Release {
            staging: self.temp.path().join("dev-verification"),
            ..Release::new(
                &self.system,
                &options,
                "1.0.0",
                &self.temp.path().join("releases"),
            )
        }
    }
    /// `release publish` with no version, as a person runs it.
    fn publish(&self, args: &[&str]) -> Result<Value> {
        let root = self.root.to_str().unwrap();
        let options = [
            "--root",
            root,
            "--dev-origin",
            DEV,
            "--production-origin",
            PRODUCTION,
        ];
        let args: Vec<String> = ["publish"]
            .iter()
            .chain(args)
            .chain(&options)
            .map(|s| s.to_string())
            .collect();
        run(&args, &self.system)
    }
    fn prepare(&self) -> Provenance {
        let release = self.release();
        let prepared = release.prepare(&self.system.commit).unwrap();
        fs::write(&release.notes, "Release notes\n").unwrap();
        prepared
    }
    fn draft(&self) -> Provenance {
        let prepared = self.prepare();
        let release = self.release();
        release.smoke(&prepared).unwrap();
        release.ensure_draft(&prepared).unwrap();
        prepared
    }
    /// Drafts the release after v0.9.0, published at the commit before its own, which GitHub
    /// lists after the draft.
    fn draft_after_v0_9_0(&self) -> Provenance {
        self.released(None);
        let previous = self.system.listed.borrow()[0].clone();
        let prepared = self.draft();
        self.system.listed.borrow_mut().push(previous);
        prepared
    }
    /// Makes the checkout Dev's as its updater leaves it, reporting `status` while it serves
    /// the commit `serving`, with `tool` as the host tool its build brings, installed. The
    /// release runs as `RUNNING`.
    fn dev(&self, serving: &str, status: &str, tool: &str) {
        fs::set_permissions(&self.root, fs::Permissions::from_mode(0o700)).unwrap();
        let origin = format!("https://github.com/{REPOSITORY}.git");
        git(&self.root, &["config", "remote.origin.url", &origin]);
        fs::write(self.root.join(".git/info/exclude"), "/.build\n/.runtime\n").unwrap();
        io::private_directory(&self.root.join("config")).unwrap();
        fs::write(
            self.root.join("config/updater.json"),
            json!({"service":"dispatch-dev.service","healthUrl":"http://127.0.0.1:5180/api/health"})
                .to_string(),
        )
        .unwrap();
        let dev = Updater::new(&self.root, Environment::Dev, &self.system).unwrap();
        let info = json!({"commit":self.system.commit,"hostManagement":1}).to_string();
        for (name, bytes) in [
            ("dashboard/index.html", "dashboard"),
            ("services/rust/dispatch-backend", tool),
            ("tooling/build-info.json", &info),
        ] {
            fs::create_dir_all(dev.active.join(name).parent().unwrap()).unwrap();
            fs::write(dev.active.join(name), bytes).unwrap();
        }
        let runtime = artifact::write_manifest(&dev.active, "0.9.0")
            .unwrap()
            .digest;
        io::private_directory(&management::directory(&dev)).unwrap();
        fs::write(management::directory(&dev).join("dispatch-host"), tool).unwrap();
        io::write_json(
            &dev.status_file,
            &json!({"status":status,"commit":serving,"digest":runtime}),
        )
        .unwrap();
        self.system.dev_runtime.replace(runtime);
        fs::write(&self.system.exe, RUNNING).unwrap();
    }
}
