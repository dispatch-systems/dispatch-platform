//! `dispatchdev review take` and `record`: a pass's findings answered, its fixes pushed, and the
//! PR body's Review line.
use super::{
    ANSWERS, CAP, Checkout, FINDINGS, Outcome, Recorded,
    findings::{self, Answered, Tag},
    folder, later, pinned, read_json, reading,
    tier::{Later, Tier},
};
use crate::{
    Result, Runner, build::Environment, change::Repository, merge::short, pr, preview, require,
    workspace,
};
use std::{fs, path::Path};

/// `dispatchdev review take`: once the reviewer answered, starts the answers to their findings
/// and removes the checkout they read. The worktree needn't be as the pass left it: they never
/// worked in it, so what is uncommitted or committed since is the change's own.
pub fn take(root: &Path, n: u32, runner: &dyn Runner) -> Result<()> {
    let pass = pinned(root, n)?;
    let dir = folder(root, n)?;
    let git = Checkout { root, runner };
    require(
        git.git(&["merge-base", "--is-ancestor", &pass.head, "HEAD"])
            .is_ok(),
        &format!(
            "The branch isn't at pass {n}'s {} or after it: go back to it before taking its \
             findings.",
            short(&pass.head)
        ),
    )?;
    let found = dir.join(FINDINGS);
    let text = fs::read_to_string(&found).map_err(|_| {
        format!(
            "{} is missing: the reviewer hasn't answered.",
            found.display()
        )
    })?;
    let (findings, dropped) = findings::parse(&text)?;
    let answers = dir.join(ANSWERS);
    if !answers.exists() {
        workspace::write_private(&answers, &findings::skeleton(&findings))?;
    }
    let count = |tag| findings.iter().filter(|finding| finding.tag == tag).count();
    println!(
        "{}: {} Important, {} Nit, {} Pre-existing, {} Question, {} Out of scope{}.",
        found.display(),
        count(Tag::Important),
        count(Tag::Nit),
        count(Tag::PreExisting),
        count(Tag::Question),
        count(Tag::OutOfScope),
        match dropped {
            0 => String::new(),
            dropped => format!(", and {dropped} Nits past the cap left unanswered"),
        }
    );
    // The reviewer answered: nobody reads their checkout any more.
    git.unread(&reading(&dir))?;
    let record = format!("`dispatchdev review record --pass {n} --model <model>`");
    println!(
        "{}",
        workspace::next(&match findings.is_empty() {
            false => vec![
                format!(
                    "Check each finding against the code and answer it in {}",
                    answers.display()
                ),
                "Commit the fixes: recording the pass pushes them and updates the PR's body"
                    .to_owned(),
                format!("Then {record}"),
            ],
            true => vec![format!("Nothing to answer: {record}")],
        })
    );
    Ok(())
}

/// `dispatchdev review record`: every finding of pass `n` answered and its fixes pushed, the
/// answers kept with the `model` that reviewed it, and the PR body's Review line written from
/// every pass so far. It pushes the fixes and updates the PR's body itself, as `dispatchdev pr`
/// does.
pub fn record(
    root: &Path,
    n: u32,
    model: &str,
    env: &Environment,
    runner: &dyn Runner,
) -> Result<()> {
    let pass = pinned(root, n)?;
    let dir = folder(root, n)?;
    let (found, _) = findings::parse(&fs::read_to_string(dir.join(FINDINGS))?)?;
    let path = dir.join(ANSWERS);
    let text = fs::read_to_string(&path).map_err(|_| {
        format!(
            "{} is missing: `dispatchdev review take --pass {n}` starts it.",
            path.display()
        )
    })?;
    let answers: Vec<Outcome> = findings::answers(&found, &text)?
        .into_iter()
        .map(outcome)
        .collect();
    let git = Checkout { root, runner };
    // The head the pass is recorded at, which `pr::publish` pushes below.
    let (_, head) = git.committed()?;
    // A pass is recorded at one head: recording it again later would vouch for what came after.
    if let Some(earlier) =
        read_json::<Recorded>(&dir.join("record.json"))?.filter(|earlier| !earlier.head.is_empty())
    {
        require(
            earlier.head == head,
            &format!(
                "Pass {n} was recorded at {}: what came after is reviewed by `dispatchdev review \
                 prepare --pass {}`.",
                short(&earlier.head),
                n + 1
            ),
        )?;
    }
    let changed = answers
        .iter()
        .any(|outcome| matches!(outcome.answer.as_str(), "fixed" | "changed"));
    require(
        !changed || head != pass.head,
        &format!(
            "Answers say fixed, but nothing was committed since {}.",
            short(&pass.head)
        ),
    )?;
    let important_fixed = answers
        .iter()
        .any(|outcome| outcome.tag == "Important" && outcome.answer == "fixed");
    // Commits no answer accounts for were reviewed by no one, and all but `main` merged in and
    // documentation need it: the pass is kept, but the review isn't done at this head.
    let unreviewed = !changed && later(root, &pass.head, &head, runner)? != Later::Nothing;
    let recorded = Recorded {
        model: model.to_owned(),
        answers,
        done: !unreviewed && (!important_fixed || n >= CAP),
        head: head.clone(),
    };
    let mut passes = vec![];
    for k in 1..n {
        let earlier: Recorded = read_json(&folder(root, k)?.join("record.json"))?
            .ok_or_else(|| format!("Pass {k} has no record: record it first."))?;
        passes.push(earlier);
    }
    passes.push(recorded);
    let mut line = summary(pass.tier, &passes);
    if let preview::Approval::Changed(paths) = preview::approval(root, runner)? {
        line.push_str(&format!(
            " · the UI changed after its preview: {}",
            paths.join(", ")
        ));
    }
    let body = pr::body_path(root)?;
    let text = fs::read_to_string(&body)?;
    workspace::write_private(&body, &pr::with_review_line(&text, &line)?)?;
    // The fixes and the body go up before the pass is kept, held to what `dispatchdev pr` holds
    // them to: a check that fails here is fixed within the pass, which isn't recorded yet.
    pr::publish(root, false, env, runner)?;
    git.pushed()?;
    let recorded = &passes[passes.len() - 1];
    workspace::write_private(
        &dir.join("record.json"),
        &serde_json::to_string_pretty(recorded)?,
    )?;
    println!("{line}");
    for outcome in recorded
        .answers
        .iter()
        .filter(|outcome| matches!(outcome.tag.as_str(), "Pre-existing" | "Out of scope"))
    {
        println!("  {}: {}", outcome.tag, outcome.what);
    }
    let merge = match Repository::of(root, runner)? {
        Repository::Platform => "`dispatchdev merge` merges it once its checks pass",
        Repository::AgentDocs => "`dispatchdev merge` merges it",
    };
    let next = match (important_fixed || unreviewed, n < CAP) {
        (true, true) if unreviewed => format!(
            "Commits since pass {n}'s {} were reviewed by no one: `dispatchdev review prepare \
             --pass {}` reviews them",
            short(&pass.head),
            n + 1
        ),
        (true, false) if unreviewed => format!(
            "Commits since pass {n}'s {} were reviewed by no one, and the review stops at pass \
             {CAP}: another needs --over-cap, once it was asked for",
            short(&pass.head)
        ),
        (true, true) => format!(
            "`dispatchdev review prepare --pass {}` reviews what fixing the Important findings \
             changed",
            n + 1
        ),
        (true, false) => format!(
            "The review stops at pass {CAP}: {merge}, unless more passes were asked for \
             (--over-cap)"
        ),
        (false, _) => format!("The review is done: {merge}"),
    };
    println!("{}", workspace::next(&[next]));
    Ok(())
}
fn outcome(answered: Answered) -> Outcome {
    Outcome {
        tag: answered.finding.tag.to_string(),
        what: answered.finding.what,
        answer: answered.answer.to_owned(),
        reason: answered.reason,
    }
}

/// The Review line of a PR reviewed in `passes` at `tier`: the tier, the passes and their
/// models, then each tag's findings by how they were answered.
pub fn summary(tier: Tier, passes: &[Recorded]) -> String {
    let mut models: Vec<&str> = vec![];
    for pass in passes {
        if !models.contains(&pass.model.as_str()) {
            models.push(&pass.model);
        }
    }
    let mut parts = vec![
        format!("Tier {tier}"),
        match passes.len() {
            1 => "1 pass".to_owned(),
            n => format!("{n} passes"),
        },
        models.join(", "),
    ];
    let all: Vec<&Outcome> = passes.iter().flat_map(|pass| &pass.answers).collect();
    for (tag, always) in [
        ("Important", true),
        ("Nit", true),
        ("Pre-existing", true),
        ("Question", false),
        ("Out of scope", false),
    ] {
        let of: Vec<&&Outcome> = all.iter().filter(|outcome| outcome.tag == tag).collect();
        if of.is_empty() && !always {
            continue;
        }
        let mut answers: Vec<(&str, usize)> = vec![];
        for outcome in &of {
            match answers
                .iter_mut()
                .find(|(answer, _)| *answer == outcome.answer)
            {
                Some((_, count)) => *count += 1,
                None => answers.push((&outcome.answer, 1)),
            }
        }
        parts.push(match answers.as_slice() {
            [] | [("noted", _)] => format!("{tag} {}", of.len()),
            _ => format!(
                "{tag} {} ({})",
                of.len(),
                answers
                    .iter()
                    .map(|(answer, count)| format!("{answer} {count}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        });
    }
    parts.join(" · ")
}
