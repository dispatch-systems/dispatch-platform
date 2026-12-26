use super::*;
use dispatch_core::manifest::people::SourceInfo;

static PAYCOM_IDS: SourceInfo = SourceInfo {
    id: "paycom",
    label: "Paycom",
    order: 10,
};
static AMAZON_IDS: SourceInfo = SourceInfo {
    id: "amazon",
    label: "Amazon",
    order: 20,
};

fn kinds(evidence: &[Evidence]) -> Vec<EvidenceKind> {
    evidence.iter().map(|e| e.kind).collect()
}
/// Someone one source knows by a name.
fn side(source: &'static SourceInfo, code: &'static str, name: &'static str) -> Side<'static> {
    Side {
        code,
        sources: BTreeSet::from([Source::new(source)]),
        names: vec![name],
        contacts: BTreeSet::new(),
        roster_phones: BTreeSet::new(),
        asked: true,
    }
}
fn pairs(
    paycom: &[(&'static str, &'static str)],
    amazon: &[(&'static str, &'static str)],
) -> Vec<Suggestion> {
    let people: Vec<Side> = paycom
        .iter()
        .map(|&(code, name)| side(&PAYCOM_IDS, code, name))
        .chain(
            amazon
                .iter()
                .map(|&(code, name)| side(&AMAZON_IDS, code, name)),
        )
        .collect();
    suggest(&people, &BTreeSet::new())
}

#[test]
fn preferred_names_and_last_initials_are_suggested_and_strangers_are_not() {
    let found = pairs(
        &[
            ("P1", "REYES, ANTONIO"),
            ("P2", "KOWALSKI, JORDAN"),
            ("P3", "BELL, MARCUS"),
        ],
        &[
            ("A1", "Tony Reyes"),
            ("A2", "Jordan K."),
            ("A3", "Devon Carter"),
        ],
    );
    let between = |p: &str, a: &str| found.iter().find(|s| s.first == p && s.second == a);
    let reyes = between("P1", "A1").unwrap();
    assert_eq!(
        kinds(&reyes.evidence),
        [EvidenceKind::SameLastName, EvidenceKind::ShortForm]
    );
    assert_eq!(reyes.evidence[1].short.as_deref(), Some("Tony"));
    assert_eq!(
        kinds(&between("P2", "A2").unwrap().evidence),
        [EvidenceKind::LastInitial, EvidenceKind::SameFirstName]
    );
    assert!(between("P3", "A3").is_none());
    assert_eq!(found.len(), 2);
}
#[test]
fn pairs_kept_apart_are_not_suggested_again() {
    let people = [
        side(&PAYCOM_IDS, "P1", "REYES, ANTONIO"),
        side(&AMAZON_IDS, "A1", "Tony Reyes"),
    ];
    let apart = BTreeSet::from([("A1".into(), "P1".into())]);
    assert!(suggest(&people, &apart).is_empty());
}
#[test]
fn a_contact_only_two_share_pairs_them_even_within_one_source() {
    let reached = |mut side: Side<'static>, phone: &'static str| {
        side.contacts.insert((Contact::Phone, phone));
        side
    };
    let people = [
        // A rehire, under a second transporter ID.
        reached(side(&AMAZON_IDS, "A1", "Sam Rivera"), "6125550123"),
        reached(side(&AMAZON_IDS, "A2", "Samuel Rivera"), "6125550123"),
        // A phone three people carry joins none of them, though one of them has left.
        reached(side(&AMAZON_IDS, "A3", "Lee Park"), "6125550100"),
        reached(side(&AMAZON_IDS, "A4", "Kim Park"), "6125550100"),
        Side {
            asked: false,
            ..reached(side(&PAYCOM_IDS, "P1", "PARK, JO"), "6125550100")
        },
    ];
    let found = suggest(&people, &BTreeSet::new());
    let rehire = found
        .iter()
        .find(|s| s.first == "A1" && s.second == "A2")
        .unwrap();
    assert_eq!(
        kinds(&rehire.evidence),
        [
            EvidenceKind::SamePhone,
            EvidenceKind::SameLastName,
            EvidenceKind::ShortForm
        ]
    );
    assert_eq!(strength(&rehire.evidence), Strength::Strong);
    // The Parks are tied by their name across sources, never by the phone.
    assert!(
        found
            .iter()
            .all(|s| !kinds(&s.evidence).contains(&EvidenceKind::SamePhone) || s.first == "A1")
    );
    assert!(!found.iter().any(|s| s.first == "A3" && s.second == "A4"));
}
#[test]
fn days_worked_count_only_where_both_sources_were_collected() {
    let [first, second, third, fourth, fifth, ninth] =
        [1, 2, 3, 4, 5, 9].map(|day| format!("2026-09-{day:02}"));
    // An inspection shows the driver at work on the second, outside Amazon's coverage.
    let clocked = BTreeSet::from([&first, &second, &fourth, &fifth]);
    let drove = BTreeSet::from([&first, &second, &third, &fourth, &fifth, &ninth]);
    let paycom = BTreeSet::from([&first, &second, &third, &fourth, &fifth]);
    let amazon = BTreeSet::from([&first, &third, &fourth, &fifth, &ninth]);
    let days = worked_days(&drove, &clocked, &amazon, &paycom).unwrap();
    assert_eq!((days.same, days.of), (Some(3), Some(4)));

    let one_day = BTreeSet::from([&second, &fourth]);
    assert!(worked_days(&drove, &clocked, &amazon, &one_day).is_none());
    let two_days = BTreeSet::from([&third, &fourth]);
    let days = worked_days(&drove, &clocked, &amazon, &two_days).unwrap();
    assert_eq!(
        (days.same, days.of, days.supports),
        (Some(1), Some(2), true)
    );
}
#[test]
fn strong_needs_the_last_name_and_a_short_form_or_every_day() {
    let e = |kind| evidence(kind);
    let days = |same: usize, of: usize| Evidence {
        same: Some(same),
        of: Some(of),
        supports: same * 2 >= of,
        ..e(EvidenceKind::WorkedDays)
    };
    let last = e(EvidenceKind::SameLastName);
    let short = e(EvidenceKind::ShortForm);
    assert_eq!(strength(&[last.clone(), short.clone()]), Strength::Strong);
    assert_eq!(strength(&[last.clone(), days(5, 5)]), Strength::Strong);
    assert_eq!(strength(&[last.clone(), days(2, 2)]), Strength::Possible);
    assert_eq!(
        strength(&[last.clone(), short, days(1, 5)]),
        Strength::Possible
    );
    assert_eq!(
        strength(&[e(EvidenceKind::LastInitial), days(4, 4)]),
        Strength::Possible
    );
}
#[test]
fn a_short_form_is_a_reason_however_common_the_name() {
    let found = pairs(&[("P1", "REED, ALEXANDRA")], &[("A1", "Alex Reed")]);
    assert_eq!(
        kinds(&found[0].evidence),
        [EvidenceKind::SameLastName, EvidenceKind::ShortForm]
    );
}

#[test]
fn a_returning_driver_needs_a_decision_before_their_old_id_joins_them() {
    let roster = |code, name, asked| {
        let mut record = side(&AMAZON_IDS, code, name);
        record.contacts.insert((Contact::Phone, "6125550123"));
        record
            .roster_phones
            .insert((Source::new(&AMAZON_IDS), "6125550123"));
        record.asked = asked;
        record
    };
    let mut records = vec![
        roster("OLD", "Sam Carter", false),
        roster("NEW", "Sam J Lee", true),
    ];
    // Only the second spelling on the old record agrees with the new one.
    records[0].names.push("Sam Lee");
    let found = suggest(&records, &BTreeSet::new());
    assert_eq!(found.len(), 1);
    assert_eq!((&*found[0].first, &*found[0].second), ("OLD", "NEW"));
    assert_eq!(
        kinds(&found[0].evidence),
        [
            EvidenceKind::SamePhone,
            EvidenceKind::SameLastName,
            EvidenceKind::SameFirstName,
        ]
    );
    let apart = BTreeSet::from([("NEW".into(), "OLD".into())]);
    assert!(suggest(&records, &apart).is_empty());
    // The old code can also sort before the current one.
    records[0].code = "BEFORE";
    let apart = BTreeSet::from([("BEFORE".into(), "NEW".into())]);
    assert!(suggest(&records, &apart).is_empty());
    records.push(roster("OTHER", "Jo Carter", false));
    assert!(suggest(&records, &BTreeSet::new()).is_empty());
    records.pop();
    records[0].roster_phones.clear();
    assert!(suggest(&records, &BTreeSet::new()).is_empty());
}
