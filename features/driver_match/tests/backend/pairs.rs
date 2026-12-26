use super::*;
use crate::api::types::EvidenceKind;

fn pair(person: &str, strength: Strength, reasons: usize) -> Pair {
    let reason = Evidence {
        kind: EvidenceKind::SameLastName,
        short: None,
        long: None,
        same: None,
        of: None,
        supports: true,
    };
    Pair {
        strength,
        person: person.to_owned(),
        candidate: format!("{person}-candidate"),
        evidence: vec![reason; reasons],
    }
}

#[test]
fn strong_pairs_come_first_then_more_reasons_then_names_and_three_at_most_for_anyone() {
    use Strength::{Possible, Strong};
    let names = BTreeMap::from([
        ("BAYLEE", "Baylee Ortiz"),
        ("ADAM", "Adam Lee"),
        ("ZOE", "Zoe Park"),
    ]);
    // Zoe and Adam tie on strength and reasons, and both are asked: their names decide.
    let pairs = vec![
        pair("ZOE", Possible, 1),
        pair("BAYLEE", Possible, 1),
        pair("ADAM", Possible, 1),
        pair("BAYLEE", Possible, 3),
        pair("BAYLEE", Strong, 1),
        pair("BAYLEE", Possible, 2),
    ];
    let asked: Vec<(&str, Strength, usize)> = ranked(pairs, |code| names[code])
        .iter()
        .map(|p| (names[p.person.as_str()], p.strength, p.evidence.len()))
        .collect::<Vec<_>>()
        .into_iter()
        .collect();
    assert_eq!(
        asked,
        [
            ("Baylee Ortiz", Strong, 1),
            ("Baylee Ortiz", Possible, 3),
            ("Baylee Ortiz", Possible, 2),
            ("Adam Lee", Possible, 1),
            ("Zoe Park", Possible, 1),
        ]
    );
}

#[test]
fn an_id_without_workdays_still_counts_its_sources_collection_days() {
    use crate::api::types::IdLink;
    use dispatch_core::manifest::people::SourceInfo;

    let amazon = Source::new(&SourceInfo {
        id: "amazon",
        label: "Amazon",
        order: 20,
    });
    let paycom = Source::new(&SourceInfo {
        id: "paycom",
        label: "Paycom",
        order: 10,
    });
    let row = |source: Source, id: &str, code: &str| IdRow {
        source: source.as_str().to_owned(),
        external_id: id.to_owned(),
        code: code.to_owned(),
        linked_by: IdLink::New,
        linked_at: "2026-09-01".to_owned(),
        actor_id: None,
    };
    let drove = BTreeSet::from(["2026-09-01", "2026-09-02", "2026-09-03"].map(String::from));
    let clocked = BTreeSet::from(["2026-09-01".to_owned()]);
    let days = Days {
        worked: BTreeMap::from([
            ((amazon, "A1".to_owned()), drove.clone()),
            ((paycom, "P1".to_owned()), clocked.clone()),
        ]),
        collected: BTreeMap::from([(amazon, drove), (paycom, clocked)]),
    };

    let joining = row(amazon, "A1", "JOIN");
    let payroll = row(paycom, "P1", "KEEP");
    let other_id = row(amazon, "A2", "KEEP");
    let (one, theirs) = worked(&[(&joining, amazon)], &days).unwrap();
    let (other, others) = worked(&[(&payroll, paycom), (&other_id, amazon)], &days).unwrap();
    let evidence = review::worked_days(&one, &other, &theirs, &others).unwrap();
    assert_eq!(
        (evidence.same, evidence.of, evidence.supports),
        (Some(1), Some(3), false)
    );
}
