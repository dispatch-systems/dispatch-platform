//! A hint is a fact about a four-digit puzzle. Keep the fact itself so later hints
//! can take it into account, even if the wording changes.
use super::{CODES, Code, feedback};
use dispatch_core::{Result, foundation::crypto};
use serde::{Deserialize, Serialize};
use std::mem::discriminant;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) enum Hint {
    Even(u8),
    Total(u8),
    Pair(usize, usize, u8),
    Greater(usize, usize),
    Parity(usize, u8),
    Includes(u8),
    Excludes(u8, u8),
    Misplaced(usize, usize, u8),
    Position(usize, u8),
}

const PLACE: [&str; 4] = ["first", "second", "third", "last"];

impl Hint {
    pub(super) fn text(&self) -> String {
        match *self {
            Self::Even(0) => "All four digits are odd.".into(),
            Self::Even(1) => "Exactly one digit is even.".into(),
            Self::Even(4) => "All four digits are even.".into(),
            Self::Even(n) => format!("Exactly {n} digits are even."),
            Self::Total(n) => format!("The digits add up to {n}."),
            Self::Pair(i, j, n) => {
                format!("The {} and {} digits add up to {n}.", PLACE[i], PLACE[j])
            }
            Self::Greater(i, j) => {
                format!("The {} digit is greater than the {}.", PLACE[i], PLACE[j])
            }
            Self::Parity(i, p) => format!(
                "The {} digit is {}.",
                PLACE[i],
                if p == 0 { "even" } else { "odd" }
            ),
            Self::Includes(d) => format!("{d} is in the code."),
            Self::Excludes(a, b) => format!("Neither {a} nor {b} is in the code."),
            Self::Misplaced(turn, _, d) => {
                format!("The {d} in attempt {turn} belongs in a different spot.")
            }
            Self::Position(i, d) => format!("The {} digit is {d}.", PLACE[i]),
        }
    }

    pub(super) fn matches(&self, code: &Code) -> bool {
        match *self {
            Self::Even(n) => code.iter().filter(|&&d| d % 2 == 0).count() == usize::from(n),
            Self::Total(n) => code.iter().sum::<u8>() == n,
            Self::Pair(i, j, n) => code[i] + code[j] == n,
            Self::Greater(i, j) => code[i] > code[j],
            Self::Parity(i, p) => code[i] % 2 == p,
            Self::Includes(d) => code.contains(&d),
            Self::Excludes(a, b) => !code.contains(&a) && !code.contains(&b),
            Self::Misplaced(_, i, d) => code.contains(&d) && code[i] != d,
            Self::Position(i, d) => code[i] == d,
        }
    }
}

pub(super) fn facts(answer: &Code, guesses: &[Code]) -> Vec<Hint> {
    let mut facts = vec![
        Hint::Even(answer.iter().filter(|&&d| d % 2 == 0).count() as u8),
        Hint::Total(answer.iter().sum()),
    ];
    for (i, &d) in answer.iter().enumerate() {
        facts.extend([
            Hint::Parity(i, d % 2),
            Hint::Includes(d),
            Hint::Position(i, d),
        ]);
        for (j, &other) in answer.iter().enumerate().skip(i + 1) {
            facts.push(Hint::Pair(i, j, d + other));
            facts.push(if d > other {
                Hint::Greater(i, j)
            } else {
                Hint::Greater(j, i)
            });
        }
    }
    let absent: Vec<_> = (0..10).filter(|d| !answer.contains(d)).collect();
    for (i, &a) in absent.iter().enumerate() {
        for &b in &absent[i + 1..] {
            facts.push(Hint::Excludes(a, b));
        }
    }
    for (turn, guess) in guesses.iter().enumerate() {
        for (i, &d) in guess.iter().enumerate() {
            if d != answer[i] && answer.contains(&d) {
                facts.push(Hint::Misplaced(turn + 1, i, d));
            }
        }
    }
    facts
}

/// Favor new kinds of fact that roughly halve the possibilities. Every two distinct
/// codes differ at some position, so a useful fact exists until just one code remains.
pub(super) fn choose(answer: &Code, guesses: &[Code], hints: &[Hint]) -> Result<Option<Hint>> {
    let mut possible = CODES.clone();
    for guess in guesses {
        let shown = feedback(answer, guess);
        possible.retain(|candidate| feedback(candidate, guess) == shown);
    }
    possible.retain(|candidate| hints.iter().all(|hint| hint.matches(candidate)));
    let total = possible.len();
    if total <= 1 {
        return Ok(None);
    }
    let mut options = Vec::new();
    for fact in facts(answer, guesses) {
        let left = possible.iter().filter(|code| fact.matches(code)).count();
        if left == 0 || left == total {
            continue;
        }
        let repeated = hints
            .iter()
            .any(|old| discriminant(old) == discriminant(&fact));
        let penalty =
            usize::from(repeated) * total + usize::from(left == 1 && total > 2) * 2 * total;
        options.push((penalty + (2 * left).abs_diff(total), fact));
    }
    let Some(best) = options.iter().map(|(score, _)| *score).min() else {
        return Ok(None);
    };
    options.retain(|(score, _)| *score <= best + total / 5);
    let index = u32::from_le_bytes(crypto::random()?) as usize % options.len();
    Ok(Some(options.swap_remove(index).1))
}
