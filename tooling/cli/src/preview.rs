//! What a change shows, approved before its PR opens. `preview` serves the checkout as it is and
//! saves a screenshot of each page the change touches, on the tab or Settings section it touches,
//! each with a link that opens on that page; the server runs on in a session of its own, at the
//! same address each time it starts again, until `preview stop` or `finish` stops it;
//! `preview approve` keeps the UI files the user was shown, by their contents, once they
//! approved them, or with `--unchanged` and why, those of a change that shows nothing new, which
//! the PR then says; and `pr` opens no PR for a change to what a page shows until those are the
//! files it would push.
use crate::{Result, Runner, dev, require, review, shot, workspace};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    net::TcpListener,
    os::unix::process::CommandExt,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

mod pages;
use pages::{page, settings_page, settings_route};

/// Where an approval is kept, in the checkout's scratch folder.
const APPROVED: &str = "preview/approved.json";
/// The UI files as the last `preview` showed them, so a change it showed is the user's to answer.
const SHOWN: &str = "preview/shown.json";
/// Why the approved files show nothing new, when they were approved without being shown.
const UNCHANGED: &str = "preview/unchanged.txt";

/// A change's UI files against what the user approved.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Approval {
    /// The change touches nothing a page shows.
    None,
    /// The files are the ones approved.
    Approved,
    /// The files are the ones approved, unseen, as showing nothing new, for the reason given.
    Unchanged(String),
    /// Nothing was approved yet.
    Missing,
    /// These differ from what was approved.
    Changed(Vec<String>),
}

/// Each UI file the change touches against `origin/main`, by the hash of its contents, or
/// `deleted`: committed, or as the worktree holds it with `worktree`.
fn files(root: &Path, worktree: bool, runner: &dyn Runner) -> Result<BTreeMap<String, String>> {
    let git = |args: &[&str]| workspace::git(runner, root, args);
    let main = git(&["merge-base", "origin/main", "HEAD"])?;
    let against = match worktree {
        true => main.clone(),
        false => format!("{main}..HEAD"),
    };
    let mut paths: Vec<String> = git(&["diff", "--name-only", "--no-renames", &against])?
        .lines()
        .map(str::to_owned)
        .collect();
    if worktree {
        paths.extend(
            git(&["ls-files", "--others", "--exclude-standard"])?
                .lines()
                .map(str::to_owned),
        );
    }
    let mut files = BTreeMap::new();
    for path in paths.into_iter().filter(|path| review::ui(path)) {
        let hash = match worktree {
            true if root.join(&path).exists() => git(&["hash-object", "--", &path])?,
            false => {
                git(&["rev-parse", "--verify", "-q", &format!("HEAD:{path}")]).unwrap_or_default()
            }
            _ => String::new(),
        };
        let hash = if hash.is_empty() {
            "deleted".to_owned()
        } else {
            hash
        };
        files.insert(path, hash);
    }
    Ok(files)
}

/// The committed change's UI files against what the user approved: a file changed since, or
/// approved and since put back as `main` has it, differs.
pub fn approval(root: &Path, runner: &dyn Runner) -> Result<Approval> {
    let now = files(root, false, runner)?;
    let path = workspace::checkout_scratch(root)?.join(APPROVED);
    let approved: Option<BTreeMap<String, String>> = match fs::read_to_string(&path) {
        Ok(text) => Some(serde_json::from_str(&text)?),
        Err(_) => None,
    };
    let approved = match (approved, now.is_empty()) {
        (None, true) => return Ok(Approval::None),
        (None, false) => return Ok(Approval::Missing),
        (Some(approved), _) => approved,
    };
    let mut changed: Vec<String> = now
        .iter()
        .filter(|(path, hash)| approved.get(*path) != Some(hash))
        .map(|(path, _)| path.clone())
        .collect();
    // An approved file the change no longer touches: put back as main had it, or the same as
    // approved because main has it now.
    for (path, hash) in approved.iter().filter(|(path, _)| !now.contains_key(*path)) {
        let committed = workspace::text(
            runner,
            &[
                "git",
                "rev-parse",
                "--verify",
                "-q",
                &format!("HEAD:{path}"),
            ],
            Some(root),
        )
        .unwrap_or_default();
        let committed = if committed.is_empty() {
            "deleted"
        } else {
            &committed
        };
        if committed != hash {
            changed.push(path.clone());
        }
    }
    changed.sort();
    if !changed.is_empty() {
        return Ok(Approval::Changed(changed));
    }
    let scratch = workspace::checkout_scratch(root)?;
    Ok(match fs::read_to_string(scratch.join(UNCHANGED)) {
        Ok(why) => Approval::Unchanged(why.trim().to_owned()),
        Err(_) => Approval::Approved,
    })
}

/// Whether the last `preview` showed the UI files as the change commits them now.
pub fn shown(root: &Path, runner: &dyn Runner) -> Result<bool> {
    let path = workspace::checkout_scratch(root)?.join(SHOWN);
    Ok(match fs::read_to_string(&path) {
        Ok(text) => {
            serde_json::from_str::<BTreeMap<String, String>>(&text)? == files(root, false, runner)?
        }
        Err(_) => false,
    })
}

/// `dispatchdev preview approve`: the UI files as the worktree holds them, kept as what the user
/// approved. Run only once they said so; or, `unchanged`, kept unseen with why they show
/// nothing new, for `pr` to tell the user in the PR.
pub fn approve(root: &Path, unchanged: Option<&str>, runner: &dyn Runner) -> Result<()> {
    let files = files(root, true, runner)?;
    require(
        !files.is_empty(),
        "The change touches nothing a page shows: there is nothing to approve.",
    )?;
    let scratch = workspace::checkout_scratch(root)?;
    let why = scratch.join(UNCHANGED);
    match unchanged.map(str::trim) {
        Some(reason) => {
            require(
                !reason.is_empty() && !reason.contains('\n'),
                "--unchanged says on one line why nothing a page shows changed.",
            )?;
            workspace::write_private(&why, reason)?;
        }
        None if why.exists() => fs::remove_file(&why)?,
        None => {}
    }
    workspace::write_private(
        &scratch.join(APPROVED),
        &serde_json::to_string_pretty(&files)?,
    )?;
    println!(
        "Kept {} UI file{} as {}: {}.",
        files.len(),
        if files.len() == 1 { "" } else { "s" },
        match unchanged {
            Some(_) => "showing nothing new",
            None => "approved",
        },
        files.keys().cloned().collect::<Vec<_>>().join(", ")
    );
    println!(
        "{}",
        workspace::next(&["Commit them, then `dispatchdev pr` opens the PR".to_owned()])
    );
    Ok(())
}

/// How long a dev server has to start: a first build of the backend takes minutes.
const STARTING: Duration = Duration::from_secs(600);

/// A page to show: a route's id, `None` for the DSP's landing page, on the platform owner's
/// own pages or a DSP's, asked for what follows `?` in its address, on one of its tabs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Page {
    pub id: Option<String>,
    pub platform: bool,
    pub query: Option<String>,
    pub tab: Option<Tab>,
}
/// A tab a page opens on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Tab {
    /// By its id, as the page's tab strip or the address (`?tab=`) names it.
    Id(String),
    /// A section of Settings, by its id: the tab is the page of Settings the server puts it on.
    Section(String),
}
impl Page {
    /// A page as `--pages` names it: `<id>`, or `platform:<id>` for the platform owner's own,
    /// each with `/<tab>` for one of its tabs and `?<query>` for what its address asks:
    /// `conduct?driver=W5DHNV`.
    pub fn named(name: &str) -> Self {
        let (platform, name) = match name.strip_prefix("platform:") {
            Some(name) => (true, name),
            None => (false, name),
        };
        let (name, query) = match name.split_once('?') {
            Some((name, query)) => (name, Some(query.to_owned())),
            None => (name, None),
        };
        let (id, tab) = match name.split_once('/') {
            Some((id, tab)) => (id, Some(Tab::Id(tab.to_owned()))),
            None => (name, None),
        };
        Self {
            id: Some(id.to_owned()),
            platform,
            query,
            tab,
        }
    }
    /// Its address, as `shot` opens it: its id, and what it asks after `?`.
    fn address(&self, id: Option<&str>) -> Option<String> {
        let id = id?;
        Some(match &self.query {
            Some(query) => format!("{id}?{query}"),
            None => id.to_owned(),
        })
    }
}

/// The server `preview` started last, kept in the checkout's scratch folder once it ends too, so
/// the next one serves at the same address and the links sent before it still open.
const SERVER: &str = "preview/server.json";
/// What `preview` kept of the server it started.
#[derive(Deserialize, Serialize)]
struct Started {
    /// Its session's leader, the process `preview` started, by its pid, and when it started and
    /// its command line as `ps` told them once it served.
    pid: i32,
    started: String,
    command: String,
    host: String,
    port: u16,
    /// What follows `/__preview/` in the link that signs the owner in.
    entry: String,
}
impl Started {
    fn origin(&self) -> String {
        format!("http://{}:{}", self.host, self.port)
    }
}
/// The server `preview` started in a checkout, while it runs.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Server {
    pub pid: i32,
    pub origin: String,
}
impl Server {
    /// How `status` and `owed` tell it, so no server runs on unnoticed.
    pub fn line(&self) -> String {
        format!(
            "Dev server: {} (pid {}), until `dispatchdev preview stop` or `finish` stops it",
            self.origin, self.pid
        )
    }
}
fn started(scratch: &Path) -> Option<Started> {
    serde_json::from_str(&fs::read_to_string(scratch.join(SERVER)).ok()?).ok()
}
/// The server `preview` started that still runs, the process its scratch folder at `scratch`
/// names, by when it started and its command line, not a later one given its pid.
fn running(scratch: &Path, runner: &dyn Runner) -> Option<Started> {
    started(scratch).filter(|started| {
        dev::identity(started.pid, runner).is_some_and(|now| {
            (now.started.as_str(), now.command.as_str())
                == (started.started.as_str(), started.command.as_str())
        })
    })
}
/// The server `preview` started in the checkout whose scratch folder is `scratch`, while it runs.
pub fn server(scratch: &Path, runner: &dyn Runner) -> Option<Server> {
    running(scratch, runner).map(|started| Server {
        pid: started.pid,
        origin: started.origin(),
    })
}
/// Starts `command` in a session of its own, both its streams in `log`: the end of the command
/// or the agent's turn that started it signals neither it nor what it starts.
pub(crate) fn detached(command: &mut Command, log: &Path) -> Result<Child> {
    // One file for both streams, so neither writes over the other.
    let output = fs::File::create(log)?;
    command
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output);
    // SAFETY: setsid is async-signal-safe, and nothing else runs between fork and exec.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    Ok(command.spawn()?)
}
/// Keeps the server whose session `pid` leads, serving at `host:port` with `entry`, as the one
/// `preview` started.
pub(crate) fn keep(
    scratch: &Path,
    pid: i32,
    host: &str,
    port: u16,
    entry: &str,
    runner: &dyn Runner,
) -> Result<()> {
    let process = dev::identity(pid, runner)
        .ok_or_else(|| format!("The dev server {pid} stopped as it started."))?;
    let started = Started {
        pid,
        started: process.started,
        command: process.command,
        host: host.to_owned(),
        port,
        entry: entry.to_owned(),
    };
    workspace::write_private(
        &scratch.join(SERVER),
        &serde_json::to_string_pretty(&started)?,
    )
}
/// Stops the checkout's dev server: the one `preview` started, found by the record in `scratch`
/// and checked to be that process, with everything its session started; then one started by
/// hand, as `dev::stop` checks it. Answers the process it stopped, if one ran.
pub fn stop(root: &Path, scratch: &Path, runner: &dyn Runner) -> Result<Option<i32>> {
    let leader = running(scratch, runner).map(|started| started.pid);
    if let Some(pid) = leader {
        // Its session is its process group, which a session's leader never leaves.
        unsafe { libc::kill(-pid, libc::SIGTERM) };
        let stopping = Instant::now();
        // Until no process is left in the group.
        while unsafe { libc::kill(-pid, 0) } == 0 {
            require(
                stopping.elapsed() < Duration::from_secs(30),
                &format!("The dev server {pid} didn't stop: stop it, then run this again."),
            )?;
            std::thread::sleep(Duration::from_millis(200));
        }
    }
    let by_hand = dev::stop(root, runner)?;
    Ok(leader.or(by_hand))
}
/// `dispatchdev preview stop`.
pub fn stop_serving(root: &Path, runner: &dyn Runner) -> Result<()> {
    match stop(root, &workspace::checkout_scratch(root)?, runner)? {
        Some(pid) => println!("Stopped the dev server {pid}."),
        None => println!("No dev server runs in this checkout."),
    }
    Ok(())
}
/// The port a new server listens on: the last one's, so its links still open, unless something
/// else holds it now; then any.
fn port(host: &str, earlier: Option<&Started>) -> u16 {
    earlier
        .map(|earlier| earlier.port)
        .filter(|port| TcpListener::bind((host, *port)).is_ok())
        .unwrap_or(0)
}

/// The checkout's dev server, serving its backend as it is now: the one running, else a new one,
/// once the one it replaces, checked to be the server it recorded, has stopped. A new one runs
/// apart from this command, at the address the last one served at, until `finish` or `preview
/// stop` stops it.
fn serving(root: &Path, runner: &dyn Runner) -> Result<dev::Status> {
    // Only a server started from the checkout's files as they are now, its pages' code aside,
    // serves it: a newer build on disk says nothing of what an older server runs.
    let status = dev::status(root, runner)?;
    if status.running && status.source_matches == Some(true) {
        return Ok(status);
    }
    // The one `preview` started too, though its record in the checkout is gone.
    let scratch = workspace::checkout_scratch(root)?;
    if let Some(pid) = stop(root, &scratch, runner)? {
        println!("Stopped the dev server {pid}: it served other code.");
    }
    // Served on the tailnet's address, so the link opens on the user's phone or laptop.
    let host = workspace::text(runner, &["tailscale", "ip", "-4"], Some(root))
        .ok()
        .and_then(|host| host.lines().next().map(str::to_owned))
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "127.0.0.1".to_owned());
    let earlier = started(&scratch);
    let port = port(&host, earlier.as_ref());
    let log = scratch.join("dev-server.log");
    let mut command = Command::new("npm");
    command
        .args(["run", "dev"])
        .current_dir(root)
        .env(workspace::NPM_LOGLEVEL.0, workspace::NPM_LOGLEVEL.1)
        .env("DISPATCH_DEV_HOST", &host)
        .env("DISPATCH_DEV_PORT", port.to_string());
    if let Some(earlier) = &earlier {
        command.env("DISPATCH_DEV_ENTRY", &earlier.entry);
    }
    let mut child = detached(&mut command, &log)?;
    println!("Starting the dev server; its log is {}.", log.display());
    let starting = Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(2));
        if let Some(exit) = child.try_wait()? {
            return Err(format!("The dev server stopped ({exit}): see {}.", log.display()).into());
        }
        // Its record comes once it serves: until then there's nothing to compare the checkout to.
        let status = dev::running(root, runner)?
            .map(|_| dev::status(root, runner))
            .transpose()?;
        if let Some(status) = awaited(status, starting.elapsed(), &log)?
            && let (Some(origin), Some(link)) = (&status.origin, &status.link)
        {
            let entry = link
                .strip_prefix(&format!("{origin}/__preview/"))
                .ok_or("The dev server's link isn't its own.")?;
            let served = origin
                .rsplit_once(':')
                .and_then(|(_, port)| port.parse().ok())
                .ok_or("The dev server's address has no port.")?;
            keep(&scratch, child.id() as i32, &host, served, entry, runner)?;
            if let Some(earlier) = earlier.filter(|earlier| earlier.origin() != *origin) {
                println!(
                    "It serves at {origin}, not {}, which something else holds: the links sent \
                     before don't open.",
                    earlier.origin()
                );
            }
            return Ok(status);
        }
    }
}
/// What a look at the server being started says: its status once it serves the checkout as it
/// is, nothing while it has yet to serve, and why it never will. It records what it serves once,
/// as it starts: what its record lacks then, no wait brings.
fn awaited(
    status: Option<dev::Status>,
    waited: Duration,
    log: &Path,
) -> Result<Option<dev::Status>> {
    let Some(status) = status.filter(|status| status.running) else {
        require(
            waited < STARTING,
            &format!(
                "The dev server didn't start in time: see {}.",
                log.display()
            ),
        )?;
        return Ok(None);
    };
    match status.source_matches {
        Some(true) => Ok(Some(status)),
        Some(false) => Err(
            "The checkout changed while the dev server started, so it serves other code: run \
             this again."
                .into(),
        ),
        None => Err(
            "The dev server started without saying what it serves: the checkout changed while \
             it started, or its backend couldn't be verified, as when the Rust build cache is \
             off or the build's settings are overridden. Leave the checkout as it is and check \
             for such a setting, then run this again."
                .into(),
        ),
    }
}

/// `dispatchdev preview`: the checkout's change as it is, served, with a screenshot of each page
/// it touches, or `pages`, wide and on a phone, in the DSP `dsp` names, else the fixture's own,
/// once `clicks` are clicked on it, each with a link that opens on it.
pub fn run(
    root: &Path,
    named: &[&str],
    dsp: Option<&str>,
    clicks: &[&str],
    runner: &dyn Runner,
) -> Result<()> {
    let files = files(root, true, runner)?;
    require(
        !files.is_empty() || !named.is_empty(),
        "The change touches nothing a page shows: --pages names pages to show anyway.",
    )?;
    let web: Vec<&String> = files
        .keys()
        .filter(|path| !path.starts_with("android/"))
        .collect();
    let mut pages: Vec<Page> = vec![];
    let wanted: Vec<Page> = match named.is_empty() {
        true => web.iter().map(|path| page(root, path)).collect(),
        false => named.iter().map(|name| Page::named(name)).collect(),
    };
    for page in wanted {
        if !pages.contains(&page) {
            pages.push(page);
        }
    }
    if !pages.is_empty() {
        let status = serving(root, runner)?;
        for page in &pages {
            let (id, tab) = match &page.tab {
                Some(Tab::Section(section)) => {
                    let id = settings_route(root).ok_or("No route draws a DSP's Settings.")?;
                    let tab = settings_page(root, section, dsp, runner)?;
                    if tab.is_none() {
                        println!(
                            "Settings shows the owner no section {section}: shown on Settings' \
                             first page."
                        );
                    }
                    (Some(id), tab)
                }
                Some(Tab::Id(tab)) => (page.id.clone(), Some(tab.clone())),
                None => (page.id.clone(), None),
            };
            let address = page.address(id.as_deref());
            let shoot = |size| {
                shot::run(
                    root,
                    &shot::Shot {
                        open: shot::Open {
                            page: address.as_deref(),
                            dsp,
                            platform: page.platform,
                            tab: tab.as_deref(),
                            widget: None,
                        },
                        who: None,
                        size,
                        theme: "light",
                        clicks,
                    },
                    runner,
                )
            };
            let opened = shoot(shot::DESKTOP)?;
            shoot(shot::PHONE)?;
            // The link signs in and the browser keeps its fragment, so it opens on the page.
            if let Some(link) = &status.link {
                println!("Its link, for the chat alone:\n{link}{opened}");
                if !clicks.is_empty() {
                    println!(
                        "The link opens before the clicks: {}.",
                        clicks.join(", then ")
                    );
                }
            }
        }
    }
    let android = files.keys().any(|path| path.starts_with("android/"));
    // Its screenshots are what the agent sends next, in the same reply: the last step the CLI
    // sees of showing the change. An app's screens come from the emulator, which it never sees.
    if !pages.is_empty() && !android {
        let shown = workspace::checkout_scratch(root)?.join(SHOWN);
        workspace::write_private(&shown, &serde_json::to_string_pretty(&files)?)?;
    }
    let mut next = vec![];
    if android {
        next.push("It changes an app's screens too: show them from the emulator".to_owned());
    }
    next.push(
        "Show the user each page's screenshots with its link under them; make what they ask and \
         run this again. Once they approve, `dispatchdev preview approve`"
            .to_owned(),
    );
    println!("{}", workspace::next(&next));
    Ok(())
}

#[cfg(test)]
mod tests;
