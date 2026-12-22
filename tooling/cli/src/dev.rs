//! Read the task's fixture receipt without starting it or creating runtime state.
use crate::{Result, Runner, api, build, workspace};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
};

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Source {
    pub commit: String,
    pub tree: String,
    pub dirty: bool,
    pub fingerprint: String,
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: i32,
    pub started: String,
    #[serde(skip_serializing)]
    pub command: String,
}
/// The process `pid` as `ps` tells it: when it started and its command line, each word once
/// spaced, or nothing once it ended.
pub fn identity(pid: i32, runner: &dyn Runner) -> Option<ProcessIdentity> {
    let line = workspace::text(
        runner,
        &[
            "env",
            "LC_ALL=C",
            "ps",
            "-ww",
            "-p",
            &pid.to_string(),
            "-o",
            "lstart=",
            "-o",
            "args=",
        ],
        None,
    )
    .ok()?;
    let words: Vec<&str> = line.split_whitespace().collect();
    // `lstart` is five words: `Tue Nov 18 09:30:00 2026`.
    let (started, command) = (words.get(..5)?, words.get(5..)?);
    Some(ProcessIdentity {
        pid,
        started: started.join(" "),
        command: command.join(" "),
    })
}
#[derive(Deserialize)]
struct Record {
    version: Option<u32>,
    root: Option<String>,
    process: Option<ProcessIdentity>,
    source: Option<Source>,
    origin: String,
    link: String,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub running: bool,
    pub origin: Option<String>,
    #[serde(skip)]
    pub link: Option<String>,
    pub process: Option<ProcessIdentity>,
    pub source: Option<Source>,
    pub checkout: Source,
    pub source_matches: Option<bool>,
    pub backend_matches: Option<bool>,
    pub reason: Option<String>,
}
impl Status {
    pub fn print(&self) {
        println!(
            "Fixture process: {}",
            if self.running {
                "running"
            } else {
                "not verified running"
            }
        );
        if let Some(origin) = &self.origin {
            println!("Origin: {origin}");
        }
        if let Some(process) = &self.process {
            println!("Process: {} (started {})", process.pid, process.started);
        }
        if let Some(source) = &self.source {
            println!(
                "Served commit: {}{}",
                source.commit,
                if source.dirty {
                    " (uncommitted source)"
                } else {
                    ""
                }
            );
        }
        println!(
            "Source matches checkout: {}",
            match self.source_matches {
                Some(true) => "yes",
                Some(false) => "no",
                None => "unknown",
            }
        );
        if let Some(reason) = &self.reason {
            println!("{reason}");
        }
    }
}

/// Whether the dev server serves `file` as it is on disk: a page's code, in an owner's `frontend`
/// folder, which Vite reads as it is saved. A change to it needs no new server.
fn live(file: &str) -> bool {
    file.split('/').any(|part| part == "frontend")
}
/// The checkout's commit, and the fingerprint of every file a server holds from its start: all
/// of them but the pages' code.
fn source(root: &Path, runner: &dyn Runner) -> Result<Source> {
    let git = |args: &[&str]| workspace::git(runner, root, args);
    let commit = git(&["rev-parse", "HEAD"])?;
    let tree = git(&["rev-parse", "HEAD^{tree}"])?;
    let dirty = !git(&["--no-optional-locks", "status", "--porcelain", "-z"])?.is_empty();
    let listed = git(&[
        "ls-files",
        "--cached",
        "--others",
        "--exclude-standard",
        "-z",
    ])?;
    let mut files: Vec<_> = listed
        .split('\0')
        .filter(|file| !file.is_empty() && !live(file))
        .collect();
    files.sort_unstable();
    files.dedup();
    let mut hash = Sha256::new();
    for file in files {
        hash.update(file.as_bytes());
        hash.update([0]);
        let path = root.join(file);
        if path.is_symlink() {
            hash.update(b"link\0");
            hash.update(fs::read_link(path)?.as_os_str().as_encoded_bytes());
        } else if path.is_file() {
            hash.update(b"file\0");
            hash.update(digest(&path)?);
        } else {
            hash.update(b"missing\0");
        }
        hash.update([0]);
    }
    Ok(Source {
        commit,
        tree,
        dirty,
        fingerprint: crate::to_hex(&hash.finalize()),
    })
}
fn digest(path: &Path) -> Result<Vec<u8>> {
    build::sha256(&mut fs::File::open(path)?)
}
/// Reuse the existing exact-input cache receipt; a stale or overridden backend has no proof.
fn backend_matches(root: &Path, runner: &dyn Runner) -> Option<bool> {
    if std::env::var_os("DISPATCH_TEST_BINARY").is_some() {
        return None;
    }
    let binary = root.join("target/debug/dispatch-backend");
    if !binary.is_file() {
        return None;
    }
    let env = std::env::vars().collect();
    if !build::eligible(root, &env, false).ok()? {
        return None;
    }
    let key = build::key(root, "debug", &env, runner).ok()?;
    let common = workspace::shared_git(root, runner).ok()?;
    let receipt =
        fs::read_to_string(common.join("dispatch-rust-builds").join(key).join("sha256")).ok()?;
    let expected = receipt
        .lines()
        .find_map(|line| line.strip_suffix("  dispatch-backend"))?;
    Some(crate::hex(expected, 64) && crate::to_hex(&digest(&binary).ok()?) == expected)
}

/// A running server, as the checkout's record names it and its process confirms.
struct Served {
    origin: String,
    link: String,
    process: ProcessIdentity,
    source: Option<Source>,
}
/// The server of the checkout at `root`, its real path: the one its record names, if the record
/// is this user's own and the process still runs as recorded, or else why none is shown.
fn served(root: &Path, runner: &dyn Runner) -> Result<std::result::Result<Served, String>> {
    let path = root.join(api::RECORD);
    if let Ok(metadata) = fs::symlink_metadata(&path)
        && (!metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.uid() != unsafe { libc::geteuid() }
            || metadata.permissions().mode() & 0o077 != 0
            || fs::canonicalize(path.parent().expect("receipt parent"))? != path.parent().unwrap())
    {
        return Ok(Err(
            "Fixture receipt must be this user's private regular file inside the checkout.".into(),
        ));
    }
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(Err(
                "No fixture receipt. Start npm run dev in this checkout.".into(),
            ));
        }
        Err(error) => return Err(error.into()),
    };
    let record: Record = match serde_json::from_str(&text) {
        Ok(record) => record,
        Err(_) => {
            return Ok(Err("Invalid fixture receipt; inspect .runtime/dev-server.json without printing its credentials.".into()));
        }
    };
    if record.version != Some(1) || record.root.as_deref() != root.to_str() {
        return Ok(Err("Fixture ownership/provenance is unknown: inspect the legacy or foreign receipt before restarting it.".into()));
    }
    let Some(process) = record.process.filter(|process| process.pid > 0) else {
        return Ok(Err("Fixture receipt has no valid process identity.".into()));
    };
    if identity(process.pid, runner).as_ref() != Some(&process) {
        return Ok(Err(
            "Fixture process ended or its identity changed; no sign-in link is exposed.".into(),
        ));
    }
    let valid_origin = record.origin.strip_prefix("http://").is_some_and(|host| {
        !host.contains(['/', '@', '?', '#'])
            && host
                .rsplit_once(':')
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok_and(|port| port > 0))
    });
    if !valid_origin
        || !record
            .link
            .starts_with(&format!("{}/__preview/", record.origin))
    {
        return Ok(Err(
            "Fixture receipt has an invalid origin or sign-in link.".into(),
        ));
    }
    Ok(Ok(Served {
        origin: record.origin,
        link: record.link,
        process,
        source: record.source,
    }))
}

pub fn status(root: &Path, runner: &dyn Runner) -> Result<Status> {
    let root = fs::canonicalize(root)?;
    let mut status = Status {
        running: false,
        origin: None,
        link: None,
        process: None,
        source: None,
        checkout: source(&root, runner)?,
        source_matches: None,
        backend_matches: backend_matches(&root, runner),
        reason: None,
    };
    let served = match served(&root, runner)? {
        Ok(served) => served,
        Err(reason) => {
            status.reason = Some(reason);
            return Ok(status);
        }
    };
    status.running = true;
    status.origin = Some(served.origin);
    status.link = Some(served.link);
    status.process = Some(served.process);
    // The same files serve the same, whichever commit holds them: committing what a server
    // was started from changes nothing it serves.
    status.source_matches = served
        .source
        .as_ref()
        .map(|source| source.fingerprint == status.checkout.fingerprint);
    status.source = served.source;
    if status.source.is_none() {
        status.reason = Some("The running fixture has no verified served-source identity.".into());
    }
    Ok(status)
}
/// The process of the checkout's dev server, if one runs: by its record and that process alone,
/// for whoever asks over and over. `status` reads every file of the checkout to say more.
pub fn running(root: &Path, runner: &dyn Runner) -> Result<Option<ProcessIdentity>> {
    let served = served(&fs::canonicalize(root)?, runner)?;
    Ok(served.ok().map(|served| served.process))
}

/// Stops the checkout's dev server, once `running` has checked it's the server its record names,
/// and waits for it to end: the process it stopped, if one ran.
pub fn stop(root: &Path, runner: &dyn Runner) -> Result<Option<i32>> {
    let Some(process) = running(root, runner)? else {
        return Ok(None);
    };
    unsafe { libc::kill(process.pid, libc::SIGTERM) };
    let stopping = std::time::Instant::now();
    while running(root, runner)?.is_some() {
        crate::require(
            stopping.elapsed() < std::time::Duration::from_secs(30),
            &format!(
                "The dev server {} didn't stop: stop it, then run this again.",
                process.pid
            ),
        )?;
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Ok(Some(process.pid))
}

#[cfg(test)]
mod tests;
