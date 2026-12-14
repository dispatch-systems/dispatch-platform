//! `dispatchdev review prepare`: the change's tier judged, and a pass's briefs written from
//! their templates, pinned to the pushed head.
use super::{
    CAP, COMMITS, Checkout, NOT_MAIN, Pass, Recorded, Review, folder, pinned, read_json, reading,
    reviews,
    tier::{self, Later, Tier},
};
use crate::{Result, Runner, change::Clone, merge::short, pr, require, workspace};
use std::{fs, path::Path};

/// How `prepare` was asked to run.
pub struct Prepare<'a> {
    pub pass: u32,
    /// A tier to use in place of the one the change's paths give.
    pub tier: Option<&'a str>,
    /// Whether a pass past `CAP` was asked for.
    pub over_cap: bool,
    /// The platform checkout the CLI runs from: a checkout with no review instructions of its
    /// own, such as the agent docs', is reviewed by these.
    pub source: Option<&'a Path>,
}
/// The checkout whose `tooling/review/` instructions a review of `root` follows: its own, else
/// those of the platform checkout the CLI runs from.
fn instructions<'a>(root: &'a Path, source: Option<&'a Path>) -> Result<&'a Path> {
    let has = |checkout: &Path| checkout.join(Review::Bugs.template()).is_file();
    match (has(root), source.filter(|source| has(source))) {
        (true, _) => Ok(root),
        (false, Some(source)) => Ok(source),
        (false, None) => Err(
            "This checkout has no review instructions (tooling/review/): run it \
                              through a platform checkout's dispatchdev."
                .into(),
        ),
    }
}

/// `dispatchdev review prepare`: the change's tier, and pass `pass`'s briefs, unless it needs
/// no review.
pub fn prepare(root: &Path, ask: &Prepare, runner: &dyn Runner) -> Result<()> {
    let n = ask.pass;
    require(n >= 1, "Passes count from 1.")?;
    require(
        n <= CAP || ask.over_cap,
        &format!("A review stops after pass {CAP}; --over-cap runs another when it was asked for."),
    )?;
    let git = Checkout { root, runner };
    let (branch, head) = git.pushed()?;
    let dir = folder(root, n)?;
    require(
        [Review::Bugs, Review::Security]
            .iter()
            .all(|review| !dir.join(review.findings()).exists()),
        &format!("Pass {n} is reviewed already: prepare pass {}.", n + 1),
    )?;
    if let Some(pinned) = read_json::<Pass>(&dir.join("pass.json"))? {
        require(
            pinned.head == head,
            &format!(
                "Pass {n} is pinned to {} already, and its reviewers may be reading it: once \
                 they stop, delete {} to pin it to {} instead.",
                short(&pinned.head),
                dir.display(),
                short(&head)
            ),
        )?;
    }
    let previous = match n {
        1 => None,
        _ => {
            let recorded: Recorded = read_json(&folder(root, n - 1)?.join("record.json"))?
                .ok_or_else(|| {
                    format!(
                        "Answer pass {} first: `dispatchdev review record --pass {}`.",
                        n - 1,
                        n - 1
                    )
                })?;
            Some((pinned(root, n - 1)?, recorded))
        }
    };
    for earlier in 1..n {
        let pass = pinned(root, earlier)?;
        require(
            pass.head != head,
            &format!(
                "Pass {earlier} reviewed {} already: commit what changes first.",
                short(&head)
            ),
        )?;
    }
    let (main, changed) = git.against_main(&head)?;
    require(
        !changed.is_empty(),
        "The branch changes nothing against origin/main.",
    )?;
    let judged = tier::judge(&changed);
    let (tier, asked) = match (ask.tier, &previous) {
        (Some(name), _) => (
            Tier::parse(name).ok_or("A tier is light, standard or sensitive.")?,
            true,
        ),
        // A later pass never reviews less than the one before: a fix that shrank the change
        // still needs what found it.
        (None, Some((previous, _))) => (previous.tier.max(judged.tier), previous.asked),
        (None, None) => (judged.tier, false),
    };
    if tier == Tier::Light {
        println!(
            "{branch} is light (documentation and tests alone): it needs no review. Its PR's \
             Review section opens `{}`.",
            pr::LIGHT
        );
        return Ok(());
    }
    let base = previous
        .as_ref()
        .map_or(main.clone(), |(pass, _)| pass.head.clone());
    // A later pass reads what the branch itself changed since the one before, and that sets
    // who reads it: the tests alone when nothing else changed, and the security reviewer only
    // for a sensitive path in it, a fix its own review asked for, or a tier that was asked for.
    // Where that can't be told, it reads the whole change again, its security reviewer too:
    // what differs since the last pass could hide the undoing of something `main` brought.
    let since = match &previous {
        Some(_) => git.since(&base, &head)?,
        None => None,
    };
    let diff = match &since {
        Some(_) if git.main_merged(&base, &head)? => {
            format!("git {} -p {base}..{head} {NOT_MAIN}", COMMITS.join(" "))
        }
        Some(_) => format!("git diff {base}..{head}"),
        None => format!("git diff {main}..{head}"),
    };
    let reads = match (&previous, &since) {
        (None, _) => Reads::Change,
        (Some(_), None) => Reads::ChangeAgain,
        (Some(_), Some(since)) if tier::later(since) == Later::Tests => Reads::Tests,
        (Some(_), Some(_)) => Reads::Since,
    };
    let security = tier == Tier::Sensitive
        && match &previous {
            None => true,
            Some((_, recorded)) => {
                asked
                    || since.is_none_or(|since| {
                        since
                            .iter()
                            .any(|file| tier::sensitive(&file.path).is_some())
                    })
                    || recorded.answers.iter().any(|outcome| {
                        outcome.security && outcome.tag == "Important" && outcome.answer == "fixed"
                    })
            }
        };
    let pass = Pass {
        pass: n,
        head: head.clone(),
        base: base.clone(),
        diff,
        tier,
        reasons: judged.reasons,
        asked,
        security,
    };
    let paths: Vec<&str> = changed.iter().map(|file| file.path.as_str()).collect();
    let fill = Fill {
        root,
        instructions: instructions(root, ask.source)?,
        dir: &dir,
        reading: &reading(&dir),
        branch: &branch,
        pass: &pass,
        reads,
        paths: &paths,
        runner,
    };
    fs::create_dir_all(&dir)?;
    // The reviewers' own checkout of the head they are pinned to: the change's worktree is free
    // to fix what its checks find while they read. A pass prepared again keeps the one it has,
    // unless that is of another head: one a prepare left that failed before it pinned the pass.
    let read = Checkout {
        root: fill.reading,
        runner,
    };
    if read.head().ok().as_ref() != Some(&head) {
        git.unread(fill.reading)?;
        let path = fill
            .reading
            .to_str()
            .ok_or("A checkout path that isn't UTF-8")?;
        // Forced over what git still remembers of one deleted with its folder.
        git.git(&["worktree", "add", "-q", "--force", "--detach", path, &head])?;
    }
    let mut written = vec![];
    for review in reviews(&pass) {
        let brief = fill.brief(review)?;
        workspace::write_private(&dir.join(review.brief()), &brief)?;
        written.push(dir.join(review.brief()).display().to_string());
    }
    workspace::write_private(
        &dir.join("pass.json"),
        &serde_json::to_string_pretty(&pass)?,
    )?;
    println!(
        "Pass {n} of {branch} at {}: {tier}{}.",
        short(&head),
        match pass.reasons.is_empty() {
            true => String::new(),
            false => format!(" ({})", pass.reasons.join(", ")),
        }
    );
    match reads {
        Reads::Tests => println!(
            "Tests alone changed since pass {}: its reviewer reads them alone.",
            n - 1
        ),
        Reads::ChangeAgain => println!(
            "A merge of more than two parents hides what changed since pass {}: it reads the \
             whole change again.",
            n - 1
        ),
        Reads::Change | Reads::Since => {}
    }
    if tier == Tier::Sensitive && !pass.security {
        println!(
            "No security review beside it: nothing sensitive changed since pass {}, whose \
             security review asked for no fix.",
            n - 1
        );
    }
    println!("Wrote {}.", written.join(" and "));
    println!(
        "{}",
        workspace::next(&[
            match pass.security {
                true => "Start the reviewer on brief.md and the security reviewer on \
                         security-brief.md, side by side, with the models the skill names"
                    .to_owned(),
                false => "Start the reviewer on brief.md with the model the skill names".to_owned(),
            },
            "They read their own checkout of that head: the worktree is free meanwhile".to_owned(),
            format!("Once they answer, `dispatchdev review take --pass {n}`"),
        ])
    );
    Ok(())
}

/// What a pass's reviewers read.
#[derive(Clone, Copy)]
enum Reads {
    /// The whole change: the first pass.
    Change,
    /// The whole change again: what changed since the pass before can't be told.
    ChangeAgain,
    /// What changed since the pass before.
    Since,
    /// The tests among it, all that changed.
    Tests,
}
/// What a brief is written from.
struct Fill<'a> {
    root: &'a Path,
    /// Where the templates and rules come from.
    instructions: &'a Path,
    dir: &'a Path,
    /// The reviewers' own checkout of the pass's head.
    reading: &'a Path,
    branch: &'a str,
    pass: &'a Pass,
    reads: Reads,
    paths: &'a [&'a str],
    runner: &'a dyn Runner,
}
impl Fill<'_> {
    fn brief(&self, review: Review) -> Result<String> {
        let template = fs::read_to_string(self.instructions.join(review.template()))?;
        let scratch = workspace::checkout_scratch(self.root)?;
        let decisions = scratch.join("decisions.md");
        require(
            decisions.exists(),
            &format!(
                "{} is missing: write what was approved there first.",
                decisions.display()
            ),
        )?;
        let last = self.pass.pass.saturating_sub(1);
        let scope = match self.reads {
            Reads::Change => "the whole change".to_owned(),
            Reads::ChangeAgain => format!(
                "the whole change again, a merge of more than two parents hiding what changed \
                 since pass {last}"
            ),
            Reads::Tests => format!("the tests changed since pass {last}, alone"),
            Reads::Since => {
                format!("what changed since pass {last}, and how it fits the rest of the change")
            }
        };
        let earlier = match self.pass.pass {
            1 => String::new(),
            n => format!(
                "\nEarlier passes' findings and the answers to them are in {}/1/ to {}/{}/; don't \
                 raise again what they settled.\n",
                scratch.join("review").display(),
                scratch.join("review").display(),
                n - 1
            ),
        };
        // The change's own rules are read as the pinned head has them, like the rest of it.
        let rules = match self.instructions == self.root {
            true => self.reading,
            false => self.instructions,
        }
        .join("tooling/review/rules.md");
        let values = [
            ("branch", self.branch.to_owned()),
            ("head", self.pass.head.clone()),
            ("diff", self.pass.diff.clone()),
            ("checkout", self.reading.display().to_string()),
            ("scope", scope),
            (
                "findings",
                self.dir.join(review.findings()).display().to_string(),
            ),
            ("purpose", purpose(self.root)?),
            ("decisions", decisions.display().to_string()),
            ("rules", rules.display().to_string()),
            ("reading", self.reading()?),
            ("earlier", earlier),
        ];
        fill(&template, &values).ok_or_else(|| {
            format!("{} names a value prepare doesn't fill.", review.template()).into()
        })
    }
    /// The instructions beyond the rules a reviewer reads for this change: `AGENTS.md`, its UI
    /// copy rule for a change to what a page shows, and the bar for tests for one to tests.
    fn reading(&self) -> Result<String> {
        let platform = Clone::of(self.root, self.runner)?
            .root
            .parent()
            .map(Path::to_path_buf)
            .ok_or("A clone without a folder")?;
        let agents = platform.join("AGENTS.md");
        let tests =
            platform.join(".claude/skills/dispatch-development/references/writing-tests.md");
        let mut lines = vec![];
        if agents.exists() {
            lines.push(format!("- {}: how code here is written.", agents.display()));
            if self.paths.iter().any(|path| ui(path)) {
                lines.push("- Its UI Copy section, for what the changed pages show.".to_string());
            }
        }
        if tests.exists() && self.paths.iter().any(|path| tier::test(path)) {
            lines.push(format!("- {}: the bar a test is held to.", tests.display()));
        }
        if lines.is_empty() {
            lines.push("- nothing beyond the rules.".to_owned());
        }
        Ok(lines.join("\n"))
    }
}

/// `template` with each `{{key}}` in it replaced by its value, read once from the template alone
/// so a value's own text stays as it is; None if it names a key `values` lacks.
fn fill(template: &str, values: &[(&str, String)]) -> Option<String> {
    let mut text = String::new();
    let mut rest = template;
    while let Some(at) = rest.find("{{") {
        let (before, after) = rest.split_at(at);
        let end = after.find("}}")?;
        let key = &after[2..end];
        text.push_str(before);
        text.push_str(&values.iter().find(|(name, _)| *name == key)?.1);
        rest = &after[end + 2..];
    }
    text.push_str(rest);
    Some(text)
}

/// Whether a path is part of what someone sees: a page's code or styles, or an Android app's
/// screens, their Compose code under `ui/` or its resources, but not their tests, nor the
/// templates `tooling/` makes them from.
pub fn ui(path: &str) -> bool {
    !path.starts_with("tooling/")
        && !tier::test(path)
        && (path.contains("/frontend/")
            || path.ends_with(".css")
            || (path.starts_with("android/")
                && path.contains("/src/main/")
                && (path.contains("/res/") || path.contains("/ui/"))))
}

/// What the change is for, from its PR body: the title, its Summary, and its Problem, Symptom
/// or Why.
fn purpose(root: &Path) -> Result<String> {
    let path = pr::body_path(root)?;
    let text = fs::read_to_string(&path).map_err(|_| {
        format!(
            "{} is missing: the brief takes the change's purpose from it.",
            path.display()
        )
    })?;
    let (title, body) = pr::titled(&text);
    let mut parts = vec![title.unwrap_or_default().to_owned()];
    for name in ["Summary", "Problem", "Symptom", "Why"] {
        if let Some(section) = pr::section(body, name).filter(|text| !text.is_empty()) {
            parts.push(section.to_owned());
        }
    }
    Ok(parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .map(|part| format!("> {}", part.replace('\n', "\n> ")))
        .collect::<Vec<_>>()
        .join("\n>\n"))
}
