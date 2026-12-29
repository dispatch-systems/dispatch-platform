//! Production is checked over ssh before a release publishes, told to install it once it's
//! published, then watched for ten minutes and its log read. Only telling it changes anything
//! there. A problem before publishing refuses it, naming what to fix, and a rerun picks up there;
//! what the log shows afterwards is reported, as the release is already published. One that
//! doesn't stay up ends in an error naming how to go back, which only the owner decides. A Slack
//! app that changed with the release is saved to paste into Slack.
use super::*;
use crate::releases::Provenance;

/// The least free space Production's disk keeps for an install. An install downloads the
/// runtime's archive and the build it's verified from, about 60 MB each in 0.0.35, unpacks the
/// build beside the running runtime and keeps the one before it, and a migration rewrites
/// tables beside the originals. 2 GB covers that several times over; a disk below it is
/// filling up whatever this release needs.
const FREE_SPACE: u64 = 2 * 1024 * 1024 * 1024;
/// What the release found on Production before publishing, kept beside the release.
pub(super) const CHECKED: &str = "production-check.json";
/// How long a release waits for collections running on Production to finish before refusing.
/// Most finish within minutes; one waiting on someone's verification may not.
const COLLECTIONS_WAIT: Duration = Duration::from_secs(10 * 60);
/// How often Production is checked again while collections run there.
const COLLECTIONS_POLL: Duration = Duration::from_secs(30);
/// How long Production's updater may take to install the release it's told of, in seconds.
const INSTALL_TAKES: u64 = 600;
/// How long Production runs a release before it's taken to stay up.
const WATCHED: Duration = Duration::from_secs(10 * 60);
/// How often it's asked how it does meanwhile.
const WATCH_POLL: Duration = Duration::from_secs(10);
/// How long it may go without answering well: its tunnel drops a request now and then.
const UNWELL: Duration = Duration::from_secs(60);
/// How long before the release its log tells the kinds of warning it always logs, in seconds.
const KNOWN_FROM: i64 = 24 * 60 * 60;
/// Puts the release before back on Production, run there.
const ROLLBACK: &str = "systemd-run --user --wait --collect \
                        ~/dispatch-platform/public/management/dispatch-host host production \
                        --root ~/dispatch-platform/public --rollback";
/// Prints when the service Production runs now started, then the time there: `@` and seconds
/// since the epoch, then seconds since it.
const SERVICE_STARTED: &str = r#"echo "$(systemctl --user show dispatch-production.service \
 --timestamp=unix -P ExecMainStartTimestamp) $(date +%s)""#;
/// The event a migration that failed logs.
const MIGRATION_FAILED: &str = "storage.migration_failed";

/// Sets `$manifest` to the Slack app manifest Production's backend makes, configured as its
/// service is, or to `null` when it can't.
const SLACK_MANIFEST: &str = r#"public=$HOME/dispatch-platform/public
manifest=$(set -a; . "$public/config/platform.env"; set +a; cd "$public/live"
 ./services/rust/dispatch-backend slack-manifest 2>/dev/null) || manifest=null"#;

/// Reads what decides whether Production can take a release now: its updater's last failure,
/// the gh it verifies releases with, its service and update timer, its own health and the
/// runtime it runs, its disk's free space and the collections a restart would interrupt, with its Slack app manifest.
fn check_script() -> String {
    format!(
        r#"set -eu
{SLACK_MANIFEST}
python3 -c 'import hashlib,json,os,pathlib,shutil,sqlite3,subprocess,sys,urllib.request
public=pathlib.Path(sys.argv[1])
failure=public/"data/platform/production-update-failure.json"
jobs=public/"data/production/jobs.sqlite"
def state(unit):
    return subprocess.run(["systemctl","--user","is-active",unit],capture_output=True,text=True).stdout.strip()
try:
    answer=json.load(urllib.request.urlopen("http://127.0.0.1:5180/api/health",timeout=10))
    health,release=answer.get("status"),answer.get("release")
except Exception as error:
    health,release=str(error),None
running=sqlite3.connect(f"file:{{jobs}}?mode=ro",uri=True).execute("SELECT count(*) FROM jobs WHERE status IN (?,?)",("running","waiting_verification")).fetchone()[0] if jobs.exists() else 0
print(json.dumps({{"failure":json.loads(failure.read_text()) if failure.exists() else None,
"gh":os.access("/usr/local/bin/gh",os.X_OK),"service":state("dispatch-production.service"),
"timer":state("dispatch-production-update.timer"),"health":health,"release":release,
"free":shutil.disk_usage(public).free,"running":running,"slackManifest":json.loads(sys.argv[2]),
"startupConfigSha256":hashlib.sha256((public/"config/platform.env").read_bytes()).hexdigest()}}))' "$public" "$manifest""#
    )
}
/// Has Production's own updater install the release `version`, in a unit of its own, so a dropped
/// connection never interrupts it. It verifies all of it, as when it finds a release by itself.
fn install_script(version: &str) -> String {
    format!(
        r#"set -eu
public=$HOME/dispatch-platform/public
systemd-run --user --wait --collect --quiet --property=UMask=0077 --property=RuntimeMaxSec=10min \
 "$public/management/dispatch-host" host production --root "$public" --release {version}"#
    )
}
/// Reads the warnings and errors Production's service logged since `since`, seconds since the
/// epoch, first those of a kind it hadn't logged the day before, with how many those are and its
/// Slack app manifest.
fn log_script(since: i64) -> Result<String> {
    // Without a zone, so what it logged within that very second counts too.
    let at = jiff::Timestamp::from_second(since)?.strftime("%FT%T");
    let from = since - KNOWN_FROM;
    Ok(format!(
        r#"set -eu -o pipefail
{SLACK_MANIFEST}
journalctl --user -u dispatch-production.service --since @{from} -o cat -q --no-pager | python3 -c 'import json,sys
manifest,at=sys.argv[1:]
known,found=set(),[]
for line in sys.stdin:
    try:
        event=json.loads(line)
    except ValueError:
        continue
    if not isinstance(event,dict) or event.get("level") not in ("warn","error"):
        continue
    fields=event.get("fields") or {{}}
    kind=json.dumps([event["level"],event.get("event"),[fields.get(name) for name in ("route","kind","status","error")]])
    if event.get("at","")<at:
        known.add(kind)
    else:
        found.append((kind in known,event))
found.sort(key=lambda each:each[0])
levels=[event["level"] for _,event in found]
print(json.dumps({{"warn":levels.count("warn"),"error":levels.count("error"),"new":sum(not old for old,_ in found),
"events":[event for _,event in found[:100]],"slackManifest":json.loads(manifest)}}))' "$manifest" {at}"#
    ))
}
pub(super) fn count(n: u64, word: &str) -> String {
    format!("{n} {word}{}", if n == 1 { "" } else { "s" })
}
fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
}
/// A failed migration as a person reads it: its database, its owner when a feature numbers its
/// own, its number and its name.
fn migration(fields: &Value) -> String {
    let owner = fields["owner"]
        .as_str()
        .map(|owner| format!(" {owner}"))
        .unwrap_or_default();
    format!(
        "{}{owner} migration {} {}",
        io::text(fields, "kind"),
        fields["id"],
        io::text(fields, "name")
    )
}

/// What keeps Production from taking a release, as `check_script` found it, but the collections
/// running there, which the release waits out.
fn problems(found: &Value) -> Vec<String> {
    let mut problems = vec![];
    if !found["failure"].is_null() {
        let failure = &found["failure"];
        problems.push(format!(
            "Production's updater has failed since {} ({} attempts): {}. Fix that on \
             Production, then rerun once its next update succeeds, which removes \
             public/data/platform/production-update-failure.json",
            io::text(failure, "since"),
            failure["attempts"],
            io::text(failure, "error")
        ));
    }
    if found["gh"] != true {
        problems.push(
            "Production has no executable /usr/local/bin/gh, which its updater verifies \
             each release with: install it there, owned by root, then rerun"
                .into(),
        );
    }
    for (field, what, unit) in [
        ("service", "service", "dispatch-production.service"),
        ("timer", "update timer", "dispatch-production-update.timer"),
    ] {
        let state = found[field]
            .as_str()
            .filter(|state| !state.is_empty())
            .unwrap_or("unknown");
        if state != "active" {
            problems.push(format!(
                "Production's {what} {unit} is {state}: start it with `systemctl --user \
                 start {unit}`, then rerun"
            ));
        }
    }
    let health = found["health"].as_str().unwrap_or("no status");
    if health != "ready" {
        problems.push(format!(
            "Production's own health check (http://127.0.0.1:5180/api/health) answered \
             {health}, not ready: read `journalctl --user -u dispatch-production` there, fix \
             it, then rerun"
        ));
    }
    let free = found["free"].as_u64().unwrap_or(0);
    if free < FREE_SPACE {
        problems.push(format!(
            "Production's disk has {} free, under the {} the release keeps for an install: \
             clear space, such as old copies in ~/dispatch-platform/backups, then rerun",
            gigabytes(free),
            gigabytes(FREE_SPACE)
        ));
    }
    problems
}

impl Release<'_> {
    /// Refuses to publish while Production couldn't take the release, naming each problem and
    /// what to do about it. Collections running there, which installing would interrupt, are
    /// waited out for up to `COLLECTIONS_WAIT` when nothing else is wrong. Answers what it found,
    /// which is kept for after the install.
    pub(super) fn check_production(&self) -> Result<Value> {
        say("Checking Production before publishing");
        let deadline = self.system.monotonic() + COLLECTIONS_WAIT;
        let mut waiting = false;
        let found = loop {
            let found = backup::reported(&self.on_production(&check_script(), 120)?, "service")?;
            let mut problems = problems(&found);
            let running = found["running"].as_u64().unwrap_or(0);
            if running > 0 && problems.is_empty() && self.system.monotonic() < deadline {
                if !waiting {
                    say(format!(
                        "Waiting up to {} minutes for {} on Production to finish",
                        COLLECTIONS_WAIT.as_secs() / 60,
                        count(running, "running collection")
                    ));
                    waiting = true;
                }
                self.system.sleep(COLLECTIONS_POLL);
                continue;
            }
            if running > 0 {
                problems.push(format!(
                    "Collections are running on Production ({running}), which installing would \
                     interrupt: rerun once they finish"
                ));
            }
            if !problems.is_empty() {
                return Err(format!(
                    "Production can't take {} yet:\n- {}",
                    self.tag,
                    problems.join("\n- ")
                )
                .into());
            }
            break found;
        };
        let free = found["free"].as_u64().unwrap_or(0);
        io::write_json(&self.output.join(CHECKED), &found)?;
        say(format!(
            "Production can take the release, with {} free",
            gigabytes(free)
        ));
        Ok(found)
    }
    /// Tells Production to install the published release at once: its updater's own checks see it
    /// as GitHub's latest only a minute or two later. Those install it when this doesn't, so
    /// `verify_production` judges the install either way.
    pub(super) fn tell_production(&self) {
        say("Telling Production to install the release");
        if let Err(error) = self.on_production(&install_script(&self.version), INSTALL_TAKES) {
            say(format!(
                "Production didn't install it when told ({error}); its updater's own checks will. \
                 `journalctl --user` there says why"
            ));
        }
    }
    /// Watches Production until it has run the release for ten minutes, then answers the
    /// warnings and errors its service logged since it started, and where the Slack app it makes
    /// is saved when that changed. Neither fails the release, which is already published: only a
    /// service that didn't stay up does, or that can't be told, whatever else goes wrong.
    pub(super) fn watch_installed(
        &self,
        prepared: &Provenance,
    ) -> Result<(Value, Option<PathBuf>)> {
        let failed = |problem| {
            format!(
                "Production installed {}, but {problem}. Find out why now. With the owner's \
                 approval, `{ROLLBACK}` on Production puts the release before back",
                self.tag
            )
        };
        let mut since = None;
        let watched = self.stays_well(prepared, &mut since).map_err(failed);
        let told = since
            .ok_or_else(|| "when its service started is unknown".into())
            .and_then(|since| self.tell_installed(since));
        if let (Err(_), Err(error)) = (&watched, &told) {
            say(format!("What it logged couldn't be told: {error}"));
        }
        watched?;
        told
    }
    /// When the service Production runs now started, seconds since the epoch, and how long it has
    /// run, both by the clock there.
    fn service_started(&self) -> Result<(i64, Duration)> {
        let printed = self.on_production(SERVICE_STARTED, 20)?;
        let (at, now) = printed
            .strip_prefix('@')
            .and_then(|printed| printed.split_once(' '))
            .ok_or("it names none")?;
        let at = at.parse()?;
        let ran = now.parse::<i64>()?.saturating_sub(at).try_into()?;
        Ok((at, Duration::from_secs(ran)))
    }
    /// Asks Production, which has just answered, how it does until it has run the release for ten
    /// minutes, setting `since` to when the service that answered then started, seconds since the
    /// epoch. Refused once it goes a minute without answering well, once that service has started
    /// again, or when it isn't seen to have stayed up by a minute after those ten.
    fn stays_well(&self, prepared: &Provenance, since: &mut Option<i64>) -> Result<()> {
        say(format!(
            "Watching Production until it has run {} for ten minutes",
            self.tag
        ));
        let began = self.system.monotonic();
        let mut well = began;
        loop {
            let answered = self.installed(prepared).is_some();
            // Once it answered or gave up, which can take a while: an outage lasts until then,
            // and one of a minute counts though it has just ended.
            let now = self.system.monotonic();
            require(
                now - well < UNWELL,
                "it went a minute without answering as ready with this release",
            )?;
            if answered {
                well = now;
            }
            // ssh fails now and then, which says nothing of how the release does.
            let unread = match self.service_started() {
                Ok((at, ran)) => {
                    // The one that answered as the watch began has run at least as long, but for
                    // the second both times are rounded by.
                    let watched = now - began;
                    let missing = watched.saturating_sub(ran + Duration::from_secs(1));
                    since.get_or_insert(at - missing.as_secs() as i64);
                    require(missing.is_zero(), "its service started again meanwhile")?;
                    // It ran that long once ssh answered, which is after its health did.
                    let ran = ran.saturating_sub(self.system.monotonic() - now);
                    if answered && ran >= WATCHED {
                        return Ok(());
                    }
                    String::new()
                }
                Err(error) => format!(": when its service started can't be read ({error})"),
            };
            require(
                now - began < WATCHED + UNWELL,
                &format!("a minute after those ten it wasn't seen to have stayed up{unread}"),
            )?;
            self.system.sleep(WATCH_POLL);
        }
    }
    /// Says what Production's service logged since `since`, and saves the Slack app it makes when
    /// that changed. A log that can't be read is only said.
    fn tell_installed(&self, since: i64) -> Result<(Value, Option<PathBuf>)> {
        let read = log_script(since)
            .and_then(|script| self.on_production(&script, 120))
            .and_then(|output| backup::reported(&output, "events"));
        match read {
            Ok(log) => Ok((
                self.tell_log(since, &log)?,
                self.changed_slack_app(&log["slackManifest"])?,
            )),
            Err(error) => {
                say(format!(
                    "Production's log since the release couldn't be read: {error}. Read \
                     `journalctl --user -u dispatch-production` there, and compare its \
                     `dispatch-backend slack-manifest` with the one in {}",
                    self.output.join(CHECKED).display()
                ));
                Ok((json!({"problem": error.to_string()}), None))
            }
        }
    }
    /// Says what Production's service logged since `since`, when it started the release, each
    /// warning and error of a new kind by itself, and answers it for the release's result.
    fn tell_log(&self, since: i64, log: &Value) -> Result<Value> {
        let events = log["events"].as_array().cloned().unwrap_or_default();
        let errors = log["error"].as_u64().unwrap_or(0);
        let warnings = log["warn"].as_u64().unwrap_or(0);
        let new = log["new"].as_u64().unwrap_or(0);
        let logged = format!(
            "Production logged {} and {} since it started {}",
            count(errors, "error"),
            count(warnings, "warning"),
            self.tag
        );
        if new == 0 {
            say(format!("{logged}, none of a new kind"));
        } else {
            let mut lines: Vec<_> = events
                .iter()
                .take(new as usize)
                .map(|event| {
                    format!(
                        "- {} {} {} {}",
                        io::text(event, "at"),
                        io::text(event, "level"),
                        io::text(event, "event"),
                        event["fields"]
                    )
                })
                .collect();
            if new > lines.len() as u64 {
                lines.push(format!("- and {} more", new - lines.len() as u64));
            }
            say(format!(
                "{logged}; {new} of a kind it hadn't logged the day before, look into each:\n{}",
                lines.join("\n")
            ));
        }
        let failed: Vec<String> = events
            .iter()
            .filter(|event| event["event"] == MIGRATION_FAILED)
            .map(|event| migration(&event["fields"]))
            .collect();
        for failure in &failed {
            say(format!("A migration failed on Production: {failure}"));
        }
        Ok(
            json!({"since":jiff::Timestamp::from_second(since)?.to_string(),"errors":errors,
            "warnings":warnings,"new":new,"migrationFailures":failed,"events":events}),
        )
    }
    /// Saves the Slack app manifest Production makes after the install when it differs from
    /// the one before publishing, answering where. A release published before Production was
    /// checked has none to compare with.
    fn changed_slack_app(&self, after: &Value) -> Result<Option<PathBuf>> {
        let checked = self.output.join(CHECKED);
        if !checked.try_exists()? {
            return Ok(None);
        }
        if after.is_null() {
            say(
                "Production printed no Slack manifest after the install, so whether its Slack \
                 app changed is unknown: run `dispatch-backend slack-manifest` there",
            );
            return Ok(None);
        }
        if io::read_json(&checked)?["slackManifest"] == *after {
            return Ok(None);
        }
        let saved = self
            .directory
            .join(format!("{}-slack-manifest.json", self.tag));
        fs::write(&saved, serde_json::to_string_pretty(after)? + "\n")?;
        say(format!(
            "The Slack app changed with this release: paste {} into the Dispatch app in Slack, \
             under App Manifest at api.slack.com/apps",
            saved.display()
        ));
        Ok(Some(saved))
    }
}
