//! The commands: how each is written, what it does and takes, and the function that runs it, which
//! reads its line and calls the library.
use crate::line::{Line, checkout};
use dispatchdev_cli::{
    Native, Result, android, api, build, change, check, ci, dev, merge, observation, owed, pr,
    preview, review, scaffold, shot, status, test, verify,
};
use serde::Serialize;
use std::path::Path;

/// A command: how it is written, what it does, and what it takes. The help is written from
/// these, and each command's line is read by its own.
pub struct Spec {
    pub name: &'static str,
    /// How it is written, in the help's left column, a line or more.
    usage: &'static [&'static str],
    /// What it does, wrapped into the help's right column.
    about: &'static str,
    pub flags: &'static [&'static str],
    /// Options that take a value, given as `--option value` or `--option=value`.
    pub options: &'static [&'static str],
    /// How many arguments it takes at most.
    pub arguments: usize,
    pub run: Run,
}
/// Who carries a command out.
pub enum Run {
    /// Its function here, given its line.
    Here(fn(&Line) -> Result<()>),
    /// The checkout's own `tooling/scaffold/cli.ts`, which reads everything but `--root` itself.
    Scaffolder,
}
const fn spec(
    name: &'static str,
    usage: &'static [&'static str],
    about: &'static str,
    run: Run,
) -> Spec {
    Spec {
        name,
        usage,
        about,
        flags: &[],
        options: &[],
        arguments: 0,
        run,
    }
}
impl Spec {
    const fn flags(mut self, flags: &'static [&'static str]) -> Self {
        self.flags = flags;
        self
    }
    const fn options(mut self, options: &'static [&'static str]) -> Self {
        self.options = options;
        self
    }
    const fn arguments(mut self, arguments: usize) -> Self {
        self.arguments = arguments;
        self
    }
    /// Its usage on one line: `shot [--page <page>] [--tab <tab>]`.
    pub fn line(&self) -> String {
        self.usage
            .iter()
            .flat_map(|part| part.split_whitespace())
            .collect::<Vec<_>>()
            .join(" ")
    }
    /// Its own help: its usage, then what it does.
    pub fn help(&self) -> String {
        format!("Usage: dispatchdev {}\n\n{}", self.line(), self.about)
    }
    /// Its rows of the help: its usage beside what it does.
    fn rows(&self) -> Vec<String> {
        let mut about = vec![String::new()];
        for word in self.about.split_whitespace() {
            let last = about.last_mut().expect("a line");
            if !last.is_empty() && last.len() + 1 + word.len() > ABOUT {
                about.push(word.to_owned());
            } else {
                if !last.is_empty() {
                    last.push(' ');
                }
                last.push_str(word);
            }
        }
        (0..self.usage.len().max(about.len()))
            .map(|row| {
                let usage = self.usage.get(row).copied().unwrap_or("");
                let about = about.get(row).map(String::as_str).unwrap_or("");
                // A usage too long for its column has its line to itself.
                if usage.len() + 2 > USAGE && !about.is_empty() {
                    format!("  {usage}\n{:USAGE$} {about}", "")
                } else {
                    format!("  {usage:<width$} {about}", width = USAGE - 2)
                        .trim_end()
                        .to_owned()
                }
            })
            .collect()
    }
}
/// The help's columns: the usage's width, and the description's.
const USAGE: usize = 35;
const ABOUT: usize = 60;

const COMMANDS: &[Spec] = &[
    spec(
        "start",
        &["start <name> [--from <ref>]"],
        "A worktree for the change beside the clone, in worktrees/<name>, or in \
         <clone>-worktrees/<name> for the agent docs' clone, on a branch of its name off \
         origin/main or --from, with its packages installed and its scratch folder, \
         ~/dispatch-platform/scratch/<name>, made for its decisions and its PR's body.",
        Run::Here(start),
    )
    .options(&["--from"])
    .arguments(1),
    spec(
        "pr",
        &["pr [--check]", "pr --skeleton --title <title>"],
        "Check the PR's title and body against the sections its type needs: the scratch \
         folder's pr-body.md, whose first line is # <title>. Once they follow them and check \
         passes on the committed tree, run here unless it passed there already, push the \
         branch and open its PR, or update the one open; --check stops before pushing. The \
         agent docs' PR needs no check. --skeleton --title instead starts pr-body.md with the \
         title and those sections, unless it's there already.",
        Run::Here(pr),
    )
    .flags(&["--skeleton", "--check"])
    .options(&["--title"]),
    spec(
        "review",
        &[
            "review prepare --pass <n>",
            "       [--tier <tier>] [--over-cap]",
            "review take --pass <n>",
            "review record --pass <n>",
            "       --model <model>",
        ],
        "A pushed change's review, a pass at a time. prepare judges its tier from the paths it \
         changes, light needing no review, and writes the pass's brief: the whole change first, \
         then what changed since the pass before, up to three passes. The reviewer reads a \
         checkout of the pinned head made for them in the pass's folder, so the worktree is free \
         meanwhile; take removes it and starts the answers to their findings; record checks each \
         is answered, pushes the fixes as pr does and writes the Review line into the PR's body. \
         Commits after a pass that no answer accounts for need another, unless they hold \
         documentation alone or main merged in as git merges it.",
        Run::Here(review),
    )
    .flags(&["--over-cap"])
    .options(&["--pass", "--tier", "--model"])
    .arguments(1),
    spec(
        "merge",
        &["merge"],
        "Squash-merge the branch's PR once nothing stops it: its required check passed on the \
         pushed head, which the agent docs have none of, its title and body on GitHub are \
         pr-body.md's, and its review is done at that head, or its Review line says why it had \
         none. Then what to tell the user: the review, and what it left for later.",
        Run::Here(merge),
    ),
    spec(
        "ci",
        &["ci [<commit>]"],
        "Why the checks on the PR's head failed: each failed job with the end of its log, and \
         whether main's latest run fails it too, which makes the fix main's. A run on a commit \
         the head replaced, the one named or the newest that failed, is said to count no \
         longer.",
        Run::Here(ci),
    )
    .arguments(1),
    spec(
        "landed",
        &["landed"],
        "Wait for main's own run of the checks on the commit the branch's PR merged as, and \
         say how it ended: an error, with each failed job's log, when it failed. Whoever \
         merged a change answers for that run.",
        Run::Here(landed),
    ),
    spec(
        "status",
        &["status"],
        "Where the change stands, from branch to merge: committed and pushed, its tier, whether \
         the user approved what it shows, its PR and required check, its review, and what \
         comes next.",
        Run::Here(status),
    ),
    spec(
        "owed",
        &["owed [<name>...] [--json]"],
        "Each change in progress, in the platform's worktrees and the agent docs', or the ones \
         named: its branch, head and PR, what comes next as status says it, through landed \
         and finish once it merged, and whose move that is: the agent's, the user's, \
         GitHub's, its reviewers', or none, ready to merge. What fails for one change is told in its \
         own entry.",
        Run::Here(owed),
    )
    .flags(&["--json"])
    .arguments(usize::MAX),
    spec(
        "preview",
        &[
            "preview [--pages <page[/tab][?query],...>]",
            "        [--dsp <dsp>] [--click <name>...]",
            "preview approve [--unchanged <why>]",
            "preview stop",
        ],
        "Show the change as it is: serve it, restarting the dev server when it serves other \
         code, and save a screenshot of each page it touches, on the tab or Settings section it \
         touches, or --pages, <page>/<tab> for a tab, <page>?<query> for what its address asks, \
         such as conduct?driver=<id>, and platform:<page> for the platform owner's own, wide and \
         on a phone, in the fixture's DSP or the one --dsp names, once each --click is clicked \
         on it, each with a link that opens on it. The server runs apart from \
         the command, at the same address each time it starts again, until stop or finish stops \
         it. Once the user approved how it looks, approve keeps its UI files: pr opens no PR for \
         a change to what a page shows until those are the files it pushes. --unchanged keeps \
         them unshown, for a change that shows nothing new, such as a refactor, and pr says why \
         in the PR's Verification.",
        Run::Here(preview),
    )
    .options(&["--pages", "--unchanged", "--dsp", "--click"])
    .arguments(1),
    spec(
        "finish",
        &["finish <name> [--abandon]", "       [--plan [--json]]"],
        "Once the change's PR merged, or with --abandon for one that never will, its worktree, \
         its branches and its scratch folder go, only at the inspected heads, and its clone, on \
         main with nothing uncommitted, moves forward to origin's main. --plan lists their \
         identity, data and blockers without removing anything.",
        Run::Here(finish),
    )
    .flags(&["--abandon", "--plan", "--json"])
    .arguments(1),
    spec(
        "check",
        &["check [--plan]"],
        "What stops the branch, then the rule checks, the TypeScript linter and clippy side by \
         side, clippy in the checkout's own build. A diff that touches what the dashboard \
         bundles also builds the dashboard alone, about half a minute, and measures its pages \
         against their size budgets, a line each; over one, it measures main's in as long \
         again, to say whether main was over first. They pass again without running on a \
         committed tree they passed on, as clippy does on Rust inputs it passed on; the checks \
         on the branch's PR run the tests. --plan only names them.",
        Run::Here(check),
    )
    .flags(&["--plan"]),
    spec(
        "test",
        &[
            "test [--all | --owner <owner>]",
            "     [--only <kind>]",
            "     [--file <path>] [--keep]",
            "     [--plan [--json]]",
        ],
        "The tests the diff touches, or --all of them, one line each, stopping at the first \
         failure: for fixing a test, as the checks on GitHub run them. --owner runs one owner's \
         of every kind, as feature:<name>, collector:<site>, core:<part>, integration:<name>, \
         app, mcp or a name alone, or --only its rust, api, frontend, browser or native ones, or \
         one --file of them. Each run builds in a folder of its own, deleted when it ends unless \
         --keep. --plan shows the same selection and build prerequisites without running \
         them, including on an uncommitted checkout.",
        Run::Here(test),
    )
    .flags(&["--all", "--keep", "--plan", "--json"])
    .options(&["--owner", "--only", "--file"]),
    spec(
        "dev",
        &[
            "dev status [--json]",
            "dev custom-id <dsp> <id>",
            "dev feature <dsp> <feature>",
            "            <on | off>",
        ],
        "The checkout's fixture server, its process and served source identity, without \
         starting, stopping or signing in. JSON omits the sign-in link and password. custom-id \
         gives a DSP there, by its name or id, a known custom ID, and feature switches one of \
         its features on or off, each through the platform owner's route as DSP \
         administration does, logged and audited as there; a server that says it is \
         Production is refused.",
        Run::Here(dev),
    )
    .flags(&["--json"])
    .arguments(4),
    spec(
        "verify",
        &["verify <feature>"],
        "A feature in progress, committed or not: whether generate would change anything, \
         what a generator left to write, the rules, TypeScript, the changed files' format and \
         lint, then its own tests as test --owner runs them.",
        Run::Here(verify),
    )
    .arguments(1),
    spec(
        "api",
        &[
            "api <method> <path>",
            "    [--dsp <dsp>] [--as <email>]",
            "    [--data <json>] [--dev]",
        ],
        "One signed-in call to the dev server npm run dev runs in the checkout: as the owner, or \
         --as a demo account; --dsp opens a DSP by its name or id. With --dev, run on Dev's host, \
         it goes to Dev as the platform owner, through a 15-minute agent session minted there. \
         The body goes to stdout and its HTTP status to stderr.",
        Run::Here(api),
    )
    .options(&["--dsp", "--as", "--data"])
    .flags(&["--dev"])
    .arguments(2),
    spec(
        "shot",
        &[
            "shot [--page <page>[?query]]",
            "     [--tab <tab> | --widget <id>]",
            "     [--click <name>...]",
            "     [--dsp <dsp> | --platform]",
            "     [--as <email>]",
            "     [--size <w>x<h>]",
            "     [--theme <light | dark>]",
        ],
        "A PNG of a page of the dev server npm run dev runs in the checkout, saved in the \
         checkout's scratch folder, whose path it prints: as the owner, in the fixture's DSP or \
         the one --dsp names, or on the platform owner's own pages with --platform, or --as a \
         demo account at the address of the DSP --dsp names, signed in as api signs in, on its \
         --tab, a page of Settings or a tab of the page, asked for what its address asks after \
         ?, once each --click, a control by its accessible name, is clicked in turn; or, with \
         --widget, Home showing that widget at every size it declares, a PNG of each grid of \
         them. The window is --size, 1920x1080 unless told, a pixel of the PNG to a pixel of it, \
         in --theme, light unless told.",
        Run::Here(shot),
    )
    .flags(&["--platform"])
    .options(&[
        "--page", "--tab", "--widget", "--dsp", "--as", "--size", "--theme", "--click",
    ]),
    spec(
        "browser",
        &[
            "browser <dev | production>",
            "        --out <absolute-file> [--write]",
        ],
        "Mint 15-minute, read-only dashboard access into a new private JSON file. Its parent \
         directory must be private. --write mints an agent's, which acts as the platform owner, \
         for Dev alone.",
        Run::Here(browser),
    )
    .options(&["--out"])
    .flags(&["--write"])
    .arguments(1),
    spec(
        "android",
        &[
            "android <doctor | apps>",
            "android prepare --app <module>",
            "        --device <serial>",
            "        [--variant <variant>]",
            "android pair --app relay",
            "        --device <serial> --dsp <dsp>",
        ],
        "Check Android tools, list apps, build and install one app incrementally, or create a \
         local fixture pairing link. Use the emulator this task opened in T3; T3 keeps control \
         of its screen. Preparation preserves app data and reports the installed APK and source.",
        Run::Here(android),
    )
    .options(&["--app", "--device", "--variant", "--dsp"])
    .arguments(1),
    spec(
        "new",
        &["new <kind> <name> [options]", "    [--dry-run] [--json]"],
        "On a branch, a feature, collector, Slack integration, agent tool or kind of slot that \
         works as written, listed where it is read, then what is generated from it, if anything \
         is: dispatchdev new lists the kinds, new <kind> a kind's options. --dry-run prints what \
         it would write, from any checkout.",
        Run::Scaffolder,
    ),
    spec(
        "add",
        &["add <piece> --to <feature>", "    [--dry-run] [--json]"],
        "A piece new feature writes, added to a feature that exists: page, sidebar <pages>, \
         tab-of <feature>, settings, api, people <source> or contract <name>. Its slot \
         entries, fields and permissions join the feature's; what it can't merge it names. \
         dispatchdev add lists the pieces.",
        Run::Scaffolder,
    ),
    spec(
        "generate",
        &["generate [--check] [--json]"],
        "Write everything generated from what the owners declare: the app's and the MCP's \
         lists, the API types and the snapshots the app's tests hold, from one incremental \
         build in the checkout's own target folder. It names each file it changed; after a \
         failure, fix it and run it again. --check writes nothing, and fails naming what would \
         change.",
        Run::Scaffolder,
    ),
    spec(
        "list",
        &["list <what> [--json]"],
        "What the product has, as the build lists it: features, collectors, slots, exposes, \
         events, integrations, tools, sources, permissions or pages.",
        Run::Scaffolder,
    ),
    spec(
        "explain",
        &["explain <owner> [--json]"],
        "What a feature or collector is made of: what it uses and who uses it, its permissions, \
         pages, tables, routes, the slots it fills and the tools needing it.",
        Run::Scaffolder,
    ),
    spec(
        "doctor",
        &["doctor [--json]"],
        "Whether the checkout is ready to make and change things: its packages, the wiring, \
         Cargo.lock, what a generator left to write, how far behind origin/main it is, and free \
         disk, each with what fixes it.",
        Run::Scaffolder,
    ),
    spec(
        "todo",
        &["todo [<owner>] [--json]"],
        "What a generator left to write, by owner: each scaffold marker's file, line and what \
         it asks for, or one owner's: a name, or feature:, collector:, integration: or core: \
         with it, app or mcp.",
        Run::Scaffolder,
    ),
    spec(
        "build",
        &["build [--release | --fixture]", "      [--cache-key]"],
        "Build the backend and support worker, with the relay app's APKs CI built in the \
         folder DISPATCH_RELAY_APPS names, or the browser tests' assessment fixture, reusing a \
         build of identical inputs.",
        Run::Here(build),
    )
    .flags(&["--release", "--fixture", "--cache-key"]),
    spec(
        "help",
        &["help [<command>]"],
        "Show this, or one command.",
        Run::Here(show_help),
    )
    .arguments(1),
];
/// The help's sections, each with its commands in order.
const SECTIONS: &[(&str, &[&str])] = &[
    (
        "A change, from start to finish:",
        &["start", "pr", "finish"],
    ),
    ("Checking a branch:", &["check", "test", "verify"]),
    (
        "Reviewing and merging:",
        &[
            "preview", "review", "ci", "merge", "landed", "status", "owed",
        ],
    ),
    ("Trying it:", &["dev", "api", "shot", "browser", "android"]),
    (
        "Making things, and reading what the product has:",
        &[
            "new", "add", "generate", "list", "explain", "doctor", "todo",
        ],
    ),
    ("", &["build", "help"]),
];

pub fn find(name: &str) -> Option<&'static Spec> {
    COMMANDS.iter().find(|spec| spec.name == name)
}
/// The whole help: every section's commands.
pub fn help() -> String {
    let mut lines = vec!["Usage: dispatchdev <command>".to_owned()];
    for (heading, names) in SECTIONS {
        lines.push(String::new());
        if !heading.is_empty() {
            lines.push((*heading).to_owned());
        }
        for name in *names {
            lines.extend(find(name).expect("a listed command").rows());
        }
    }
    lines.push(String::new());
    lines.push(
        "All but browser work on the checkout the current directory is in, or on --root\n\
         <directory>. dispatchdev <command> --help shows one."
            .to_owned(),
    );
    lines.join("\n")
}

pub fn unknown(name: &str) -> Box<dyn std::error::Error + Send + Sync> {
    format!("Unknown command {name}. Run dispatchdev help.").into()
}

fn start(line: &Line) -> Result<()> {
    let name = line.name()?;
    let base = line.option("--from").unwrap_or("origin/main");
    change::start(&line.root()?, name, base, &Native)
}
fn pr(line: &Line) -> Result<()> {
    match (line.flag("--skeleton"), line.option("--title")) {
        (true, _) if line.flag("--check") => Err("Choose --check or --skeleton.".into()),
        (true, Some(title)) => pr::start_body(&line.root()?, title),
        (true, None) => Err("--skeleton needs the --title it starts with.".into()),
        (false, Some(_)) => {
            Err("--title goes with --skeleton: then the body's first line gives it.".into())
        }
        (false, None) => {
            let env = std::env::vars().collect();
            pr::run(&line.root()?, line.flag("--check"), &env, &Native)
        }
    }
}
fn review(line: &Line) -> Result<()> {
    let action = line.name()?;
    let pass: u32 = line
        .option("--pass")
        .ok_or_else(|| format!("review {action} needs --pass <n>."))?
        .parse()
        .map_err(|_| "--pass is a number, from 1.")?;
    match action {
        "prepare" => {
            line.only(action, &["--pass", "--tier", "--over-cap"])?;
            review::prepare(
                &line.root()?,
                &review::Prepare {
                    pass,
                    tier: line.option("--tier"),
                    over_cap: line.flag("--over-cap"),
                    source: std::env::var_os("DISPATCHDEV_SOURCE")
                        .as_deref()
                        .map(Path::new),
                },
                &Native,
            )
        }
        "take" => {
            line.only(action, &["--pass"])?;
            review::take(&line.root()?, pass, &Native)
        }
        "record" => {
            line.only(action, &["--pass", "--model"])?;
            review::record(
                &line.root()?,
                pass,
                line.option("--model")
                    .filter(|model| !model.is_empty())
                    .ok_or("review record needs --model <model>.")?,
                &std::env::vars().collect(),
                &Native,
            )
        }
        _ => Err("Choose review prepare, take or record.".into()),
    }
}
fn merge(line: &Line) -> Result<()> {
    merge::run(&line.root()?, &Native)
}
fn ci(line: &Line) -> Result<()> {
    ci::run(
        &line.root()?,
        line.arguments.first().map(String::as_str),
        std::time::SystemTime::now(),
        &Native,
        &mut std::io::stdout(),
    )
}
fn landed(line: &Line) -> Result<()> {
    ci::landed(&line.root()?, &Native, &mut std::io::stdout())
}
fn status(line: &Line) -> Result<()> {
    status::run(&line.root()?, std::time::SystemTime::now(), &Native)
}
fn owed(line: &Line) -> Result<()> {
    let names: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
    let env = std::env::vars().collect();
    owed::run(&line.root()?, &names, line.flag("--json"), &env, &Native)
}
fn preview(line: &Line) -> Result<()> {
    match line.arguments.first().map(String::as_str) {
        None => {
            let pages: Vec<&str> = line
                .option("--pages")
                .map(|pages| pages.split(',').filter(|page| !page.is_empty()).collect())
                .unwrap_or_default();
            let clicks = line.values("--click");
            preview::run(
                &line.root()?,
                &pages,
                line.option("--dsp"),
                &clicks,
                &Native,
            )
        }
        Some(action @ ("approve" | "stop")) if line.option("--pages").is_some() => {
            Err(format!("preview {action} takes no --pages.").into())
        }
        Some("approve") => preview::approve(&line.root()?, line.option("--unchanged"), &Native),
        Some("stop") => preview::stop_serving(&line.root()?, &Native),
        Some(_) => Err("Choose preview, preview approve or preview stop.".into()),
    }
}
fn finish(line: &Line) -> Result<()> {
    let name = line.name()?;
    let abandon = line.flag("--abandon");
    if plan_only(line)? {
        let plan = change::finish_plan(&line.root()?, name, abandon, &Native)?;
        return show(line, &plan, change::FinishPlan::print);
    }
    change::finish(&line.root()?, name, abandon, &Native)
}
fn check(line: &Line) -> Result<()> {
    let root = line.root()?;
    let plan = check::plan(&root, &Native)?;
    if line.flag("--plan") {
        check::print(&plan);
        return Ok(());
    }
    check::here(&root, "check", &Native)?;
    let env = std::env::vars().collect();
    match check::execute(&root, &plan, &env, &Native)? {
        true => {
            println!("{}", check::NEXT);
            Ok(())
        }
        false => Err("A check failed.".into()),
    }
}
fn test(line: &Line) -> Result<()> {
    let plan_only = plan_only(line)?;
    let tests = chosen_tests(line)?;
    if plan_only {
        let plan = test::plan(&line.root()?, tests, &Native)?;
        return show(line, &plan, test::Plan::print);
    }
    match test::run(&line.root()?, tests, line.flag("--keep"), &Native)? {
        true => Ok(()),
        false => Err("A test failed.".into()),
    }
}
/// The tests `test`'s line asks for.
fn chosen_tests(line: &Line) -> Result<test::Tests<'_>> {
    for option in ["--owner", "--only", "--file"] {
        if line.values(option).len() > 1 {
            return Err(format!("{option} takes one: run each on its own.").into());
        }
    }
    let (only, file) = (line.option("--only"), line.option("--file"));
    match (line.flag("--all"), line.option("--owner")) {
        (true, Some(_)) => Err("Choose --all or --owner.".into()),
        (_, Some(_)) if only.is_some() && file.is_some() => Err("Choose --only or --file.".into()),
        (_, Some(owner)) => Ok(test::Tests::Owner { owner, only, file }),
        (_, None) if only.is_some() || file.is_some() => {
            Err("--only and --file choose among an --owner's tests.".into())
        }
        (true, None) => Ok(test::Tests::All),
        (false, None) => Ok(test::Tests::Affected),
    }
}
fn dev(line: &Line) -> Result<()> {
    let arguments: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
    let (dsp, change) = match arguments.as_slice() {
        ["status"] => {
            let status = dev::status(&line.root()?, &Native)?;
            return show(line, &status, dev::Status::print);
        }
        [_, ..] if line.flag("--json") => return Err("--json goes with dev status.".into()),
        ["custom-id", dsp, id] => (*dsp, api::Change::CustomId(id)),
        ["feature", dsp, feature, state @ ("on" | "off")] => (
            *dsp,
            api::Change::Feature {
                feature,
                enabled: *state == "on",
            },
        ),
        _ => {
            return Err(
                "Use dispatchdev dev status [--json], dev custom-id <dsp> <id> \
                        or dev feature <dsp> <feature> <on | off>."
                    .into(),
            );
        }
    };
    println!("{}", api::change(&line.root()?, dsp, change, &Native)?);
    Ok(())
}
fn verify(line: &Line) -> Result<()> {
    let feature = line.name()?;
    match verify::run(&line.root()?, feature, &Native)? {
        true => Ok(()),
        false => Err(Quiet.into()),
    }
}
fn api(line: &Line) -> Result<()> {
    let [method, path] = line.arguments.as_slice() else {
        return Err(line.usage());
    };
    let call = api::Call {
        method,
        path,
        dsp: line.option("--dsp"),
        who: line.option("--as"),
        data: line.option("--data"),
    };
    let done = if line.flag("--dev") {
        api::run_dev(call, &Native)?
    } else {
        api::run(&line.root()?, call, &Native)?
    };
    match done {
        true => Ok(()),
        false => Err("The call failed.".into()),
    }
}
fn shot(line: &Line) -> Result<()> {
    let clicks = line.values("--click");
    let shot = shot::Shot {
        open: shot::Open {
            page: line.option("--page"),
            dsp: line.option("--dsp"),
            platform: line.flag("--platform"),
            tab: line.option("--tab"),
            widget: line.option("--widget"),
        },
        who: line.option("--as"),
        size: line.option("--size").unwrap_or(shot::DESKTOP),
        theme: line.option("--theme").unwrap_or("light"),
        clicks: &clicks,
    };
    shot::run(&line.root()?, &shot, &Native).map(drop)
}
fn browser(line: &Line) -> Result<()> {
    let target = line.name()?;
    let output = line.option("--out").ok_or_else(|| line.usage())?;
    let summary = observation::run(
        &observation::dev_root()?,
        target,
        Path::new(output),
        line.flag("--write"),
        &Native,
    )?;
    println!("{}", serde_json::to_string(&summary)?);
    Ok(())
}
fn android(line: &Line) -> Result<()> {
    let action = line.name()?;
    let required = |name| {
        line.option(name)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| format!("android {action} needs {name}."))
    };
    let action = match action {
        "doctor" => {
            line.only(action, &[])?;
            android::Action::Doctor
        }
        "apps" => {
            line.only(action, &[])?;
            android::Action::Apps
        }
        "prepare" => {
            line.only(action, &["--app", "--device", "--variant"])?;
            android::Action::Prepare {
                app: required("--app")?,
                device: required("--device")?,
                variant: line.option("--variant"),
            }
        }
        "pair" => {
            line.only(action, &["--app", "--device", "--dsp"])?;
            android::Action::Pair {
                app: required("--app")?,
                device: required("--device")?,
                dsp: required("--dsp")?,
            }
        }
        _ => return Err("Choose android doctor, apps, prepare or pair.".into()),
    };
    android::run(&line.root()?, action, &Native)
}
fn build(line: &Line) -> Result<()> {
    let root = line.root()?;
    let env = std::env::vars().collect();
    let (release, fixture) = (line.flag("--release"), line.flag("--fixture"));
    if line.flag("--cache-key") {
        // The backend and worker's entry: CI restores it in place of building them.
        if fixture {
            return Err("The assessment fixture's entry has no --cache-key.".into());
        }
        let profile = if release { "release" } else { "debug" };
        let key = if build::eligible(&root, &env, true)? {
            build::key(&root, profile, &env, &Native)?
        } else {
            String::new()
        };
        println!("key={key}");
        return Ok(());
    }
    let artifact = match (release, fixture) {
        (true, true) => return Err("Choose --release or --fixture.".into()),
        (true, false) => &build::RELEASE,
        (false, true) => &build::FIXTURE,
        (false, false) => &build::DEBUG,
    };
    // The runtime hands out the relay app; the assessment fixture is no runtime.
    if !fixture {
        let apps = std::env::var_os(build::relay::APPS).filter(|apps| !apps.is_empty());
        build::relay::pack(&root, apps.as_deref().map(Path::new))?;
    }
    build::build(&root, artifact, &env, &Native)
}
fn show_help(line: &Line) -> Result<()> {
    match line.arguments.first() {
        Some(name) => println!("{}", find(name).ok_or_else(|| unknown(name))?.help()),
        None => println!("{}", help()),
    }
    Ok(())
}
/// A command the checkout's scaffolder runs: every argument but `--root` passes to it as given,
/// so its own lists of options are the only ones. It says why it failed itself.
pub fn scaffold(command: &str, args: Vec<String>) -> Result<()> {
    let (mut root, mut rest) = (None, vec![]);
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if arg == "--root" {
            root = Some(args.next().ok_or("--root needs a value")?);
        } else if let Some(value) = arg.strip_prefix("--root=") {
            root = Some(value.to_owned());
        } else {
            rest.push(arg);
        }
    }
    match scaffold::run(&checkout(root.as_deref())?, command, &rest)? {
        true => Ok(()),
        false => Err(Quiet.into()),
    }
}
/// Whether the line asks for the plan alone, which is all `--json` goes with.
fn plan_only(line: &Line) -> Result<bool> {
    let plan = line.flag("--plan");
    if line.flag("--json") && !plan {
        return Err("--json needs --plan.".into());
    }
    Ok(plan)
}
/// Prints `answer` as JSON when the line asks for it, or with `print`.
fn show<T: Serialize>(line: &Line, answer: &T, print: fn(&T)) -> Result<()> {
    if line.flag("--json") {
        println!("{}", serde_json::to_string_pretty(answer)?);
    } else {
        print(answer);
    }
    Ok(())
}
/// A failure that has said why already.
#[derive(Debug)]
struct Quiet;
impl std::fmt::Display for Quiet {
    fn fmt(&self, _: &mut std::fmt::Formatter) -> std::fmt::Result {
        Ok(())
    }
}
impl std::error::Error for Quiet {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_command_has_a_section_and_every_section_a_command() {
        let listed: Vec<&str> = SECTIONS
            .iter()
            .flat_map(|(_, names)| names.iter().copied())
            .collect();
        let mut names: Vec<&str> = COMMANDS.iter().map(|spec| spec.name).collect();
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        names.sort_unstable();
        assert_eq!(sorted, names);
    }
    #[test]
    fn the_help_fits_its_columns() {
        for line in help().lines() {
            assert!(line.len() <= USAGE + 1 + ABOUT, "{line}");
        }
    }
}
