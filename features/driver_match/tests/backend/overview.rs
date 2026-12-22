use super::*;
use crate::api::types::Strength;

fn person(code: &str, role: PersonRole) -> Person {
    Person {
        code: code.to_owned(),
        name: code.to_owned(),
        role,
        title: None,
        given: None,
        ids: vec![],
        photo: None,
    }
}

#[test]
fn the_page_opens_with_those_still_there_and_whoever_it_asks_about_and_counts_the_rest() {
    use PersonRole::{Driver, Former, Offboarded, Office};
    let overview = Overview {
        checked_at: None,
        sources: vec![],
        // Someone back under a new ID, who may be the one offboarded before.
        questions: vec![Question::Pair {
            person: "REHIRE".to_owned(),
            candidate: "BEFORE".to_owned(),
            strength: Strength::Strong,
            evidence: vec![],
        }],
        people: vec![
            person("BEFORE", Offboarded),
            person("GONE", Offboarded),
            person("OFFICE", Office),
            person("QUIET", Former),
            person("REHIRE", Driver),
        ],
    };
    let codes =
        |people: &[Person]| -> Vec<String> { people.iter().map(|p| p.code.clone()).collect() };
    let page = overview.page();
    assert_eq!(codes(&page.people), ["BEFORE", "OFFICE", "REHIRE"]);
    assert_eq!((page.left.former, page.left.offboarded), (1, 2));
    let left: Vec<&str> = overview.left().iter().map(|p| p.code.as_str()).collect();
    assert_eq!(left, ["BEFORE", "GONE", "QUIET"]);
}
