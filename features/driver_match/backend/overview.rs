//! What the page and its count read: everyone with a code, as the sources the DSP has on
//! describe them, and the questions waiting for a person. The page opens with those still there;
//! those who have left are read apart.
use super::gather::{Gathered, Known};
use super::{CHECKED, IdRow, pairs};
use crate::api::types::{DriverMatch, IdLink, LeftCounts, Person, Question};
use dispatch_core::{
    Result, State,
    db::Store,
    foundation::names,
    manifest::people::{PersonRole, Source},
    server::cache::{PEOPLE, Scope},
};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, atomic::Ordering},
};

/// Everyone with a code, by name, and the questions waiting about them.
#[derive(Serialize)]
pub struct Overview {
    pub checked_at: Option<String>,
    pub sources: Vec<Source>,
    pub questions: Vec<Question>,
    pub people: Vec<Person>,
}
impl Overview {
    /// The Driver Match page, as it opens.
    pub(crate) fn page(&self) -> DriverMatch {
        let asked: BTreeSet<&str> = self.questions.iter().flat_map(Question::people).collect();
        let having = |role| self.people.iter().filter(|p| p.role == role).count();
        DriverMatch {
            checked_at: self.checked_at.clone(),
            sources: self.sources.clone(),
            questions: self.questions.clone(),
            people: self
                .people
                .iter()
                .filter(|p| !p.role.left() || asked.contains(p.code.as_str()))
                .cloned()
                .collect(),
            left: LeftCounts {
                former: having(PersonRole::Former),
                offboarded: having(PersonRole::Offboarded),
            },
        }
    }
    /// Everyone who has left.
    pub(crate) fn left(&self) -> Vec<&Person> {
        self.people.iter().filter(|p| p.role.left()).collect()
    }
}

/// The overview, kept among the DSP's people as what it is made from is (`Known::shared`).
pub(crate) fn shared(store: &Store, state: &State, dsp: &str) -> Result<Arc<Overview>> {
    state.read_cache.shared(
        Scope::tenant(PEOPLE, dsp),
        "driver_match.overview".to_owned(),
        state.data_revision.load(Ordering::Relaxed),
        || overview(store, dsp, &*Known::shared(store, state, dsp)?),
    )
}

pub(super) fn overview(store: &Store, dsp: &str, known: &Known) -> Result<Overview> {
    let gathered = &known.gathered;
    let held = gathered.held();
    let people = people(gathered, &held);
    let questions = questions(store, dsp, known, &held, &people)?;
    let checked_at = store
        .dsp(dsp)?
        .setting(CHECKED, Value::Null)?
        .as_str()
        .map(str::to_owned);
    let mut people: Vec<Person> = people.into_values().collect();
    people.sort_by(|a, b| names::compare(&a.name, &b.name).then_with(|| a.code.cmp(&b.code)));
    Ok(Overview {
        checked_at,
        sources: gathered.sources.clone(),
        questions,
        people,
    })
}

/// Everyone with a code, by it.
fn people(
    gathered: &Gathered,
    held: &BTreeMap<&str, Vec<(&IdRow, Source)>>,
) -> BTreeMap<String, Person> {
    held.iter()
        .map(|(code, ids)| ((*code).to_owned(), gathered.person(code, ids)))
        .collect()
}

/// The questions waiting: the pairs that may be one person, the strongest first, then the
/// IDs a name written another way joined to someone, which nobody has confirmed. Only shared roster phone questions can include an offboarded record.
fn questions(
    store: &Store,
    dsp: &str,
    known: &Known,
    held: &BTreeMap<&str, Vec<(&IdRow, Source)>>,
    people: &BTreeMap<String, Person>,
) -> Result<Vec<Question>> {
    let apart: BTreeSet<(String, String)> = store
        .dsp(dsp)?
        .query_as::<(String, String)>("SELECT first,second FROM people_apart", [])?
        .into_iter()
        .collect();
    let pairs = pairs::pairs(held, people, &known.gathered.found, &known.days, &apart);
    let mut asked: Vec<&Person> = people.values().filter(|p| !p.role.left()).collect();
    asked.sort_by(|a, b| names::compare(&a.name, &b.name).then_with(|| a.code.cmp(&b.code)));
    let variants = asked.into_iter().flat_map(|person| {
        person
            .ids
            .iter()
            .filter(|id| id.linked_by == IdLink::Variant)
            .map(|id| Question::Variant {
                person: person.code.clone(),
                source: id.source,
                id: id.id.clone(),
            })
    });
    Ok(pairs
        .into_iter()
        .map(|pair| Question::Pair {
            person: pair.person,
            candidate: pair.candidate,
            strength: pair.strength,
            evidence: pair.evidence,
        })
        .chain(variants)
        .collect())
}

#[cfg(test)]
#[path = "../tests/backend/overview.rs"]
mod tests;
