//! A failed job's log: the lines its failed step wrote, and the tests they name.
use crate::{REPOSITORY, Runner, github};
use std::path::Path;

/// A job's whole log, which GitHub hands out once the job ended: `gh run view --log-failed`
/// has none until every job of the run did. Empty when it can't be had.
pub(super) fn log(root: &Path, job: u64, runner: &dyn Runner) -> String {
    github::download(
        runner,
        root,
        &[
            "api",
            "--allow-escape-sequences",
            &format!("repos/{REPOSITORY}/actions/jobs/{job}/logs"),
        ],
    )
    .unwrap_or_default()
}
/// The lines of a job's log its failed `step` wrote: the log is the whole job's, and what
/// follows a failed step is the job going on and cleaning up. They are those stamped within the
/// step's seconds, up to where the next step starts once it said what failed, since a second
/// may hold two steps. All of them where GitHub names no such step. Each without its time and
/// the colours within it.
pub(super) fn lines(log: &str, step: Option<&(String, String)>) -> Vec<String> {
    // To the second, as a step's times are.
    let second = |time: &str| time.get(..19).unwrap_or(time).to_owned();
    let step = step.map(|(started, ended)| second(started)..=second(ended));
    let mut lines: Vec<String> = log
        .trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| {
            let (time, text) = line.split_once(' ').unwrap_or((line, ""));
            step.as_ref()
                .is_none_or(|step| step.contains(&second(time)))
                .then(|| plain(text).trim_end().to_owned())
        })
        .collect();
    let starts = |line: &String| line.starts_with("##[group]Run ") || line == "Post job cleanup.";
    if let Some(failed) = lines.iter().position(|line| line.starts_with("##[error]"))
        && let Some(next) = lines[failed..].iter().position(starts)
    {
        lines.truncate(failed + next);
    }
    lines
}
/// `text` without its terminal colours: each escape sequence up to the letter that ends it.
fn plain(text: &str) -> String {
    let mut plain = String::new();
    let mut characters = text.chars();
    while let Some(character) = characters.next() {
        if character != '\u{1b}' {
            plain.push(character);
        } else if characters.next() == Some('[') {
            characters.find(|character| character.is_ascii_alphabetic());
        }
    }
    plain
}
/// What a failed log says failed, each as its own line without what differs between runs (the
/// worker's number, the duration, the thread's id): failing tests, compiler and lint errors by
/// their code, and what `cargo audit` denies. A summary such as `[fail] test:ui`, or a bare
/// error, names nothing that failed, so it isn't one.
pub(super) fn failing<Line: AsRef<str>>(lines: &[Line]) -> Vec<String> {
    // A worker's number, a duration, a thread's id: a bare count, or a number with a unit or in
    // brackets. A version such as 0.3.41 stays.
    let varies = |token: &str| {
        let inner = token.trim_matches(['(', ')', '[', ']']);
        let number = inner
            .strip_suffix("ms")
            .or_else(|| inner.strip_suffix('s'))
            .unwrap_or(inner);
        let numeric = !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit() || b == b'.');
        numeric && (number.bytes().all(|b| b.is_ascii_digit()) || number != inner || inner != token)
    };
    // The advisories `cargo audit denies:` lists, a `- ` line each, until another line.
    let mut denied = false;
    let mut failing: Vec<String> = lines
        .iter()
        .map(|line| line.as_ref().trim())
        .filter(|line| {
            denied = (denied && line.starts_with("- ")) || line.starts_with("cargo audit denies:");
            (denied && line.starts_with("- "))
                || line.starts_with('✘')
                || line.starts_with('✖')
                || line.starts_with("FAIL [")
                || line.starts_with("test at ")
                || line.starts_with("error[")
                || line.contains(" panicked at ")
        })
        .map(|line| {
            line.split_whitespace()
                .filter(|token| !varies(token))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    failing.sort();
    failing.dedup();
    failing
}
/// Whether a job fails the same way in two runs, by what each failed log says failed: only when
/// everything that fails in `ours` fails in `theirs` too. `None` when either names nothing that
/// failed, so its log can't say.
pub(super) fn same_way<Line: AsRef<str>>(ours: &[Line], theirs: &[Line]) -> Option<bool> {
    let (ours, theirs) = (failing(ours), failing(theirs));
    (!ours.is_empty() && !theirs.is_empty()).then(|| ours.iter().all(|test| theirs.contains(test)))
}
