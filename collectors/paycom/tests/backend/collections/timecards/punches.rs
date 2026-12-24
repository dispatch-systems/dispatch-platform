use super::*;

fn chicago() -> TimeZone {
    clock::zone("America/Chicago").unwrap()
}
fn period() -> EmployeeTimecardPeriod {
    EmployeeTimecardPeriod {
        from: "2026-09-06".into(),
        to: "2026-09-19".into(),
    }
}
/// A punch at a Chicago clock time, as the API sends one: with an offset that isn't Chicago's
/// that day.
fn punch(date: &str, clock: &str, kind: &str) -> Value {
    let at = format!("{date}T{clock}-06:00");
    json!({"entrytype":1,"punchtime":at,"punchtype":kind,"isdeleted":0})
}
fn day<'a>(cards: &'a [Value], date: &str) -> &'a Value {
    cards.iter().find(|card| card["date"] == date).unwrap()
}
fn shown(card: &Value) -> Vec<(Value, Value, Value, Value)> {
    card["punches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            (
                p["in"].clone(),
                p["inKind"].clone(),
                p["out"].clone(),
                p["outKind"].clone(),
            )
        })
        .collect()
}

#[test]
fn punches_become_a_periods_cards_paired_on_the_day_their_shift_began() {
    let rows = [
        // Sent out of order: a full day with a lunch.
        punch("2026-09-07", "17:00", "OD"),
        punch("2026-09-07", "08:00", "ID"),
        punch("2026-09-07", "12:00", "OL"),
        punch("2026-09-07", "12:30", "IL"),
        // A shift that ends after midnight, with a break, stays on the day it began.
        punch("2026-09-08", "22:00", "ID"),
        punch("2026-09-09", "01:00", "OB"),
        punch("2026-09-09", "01:15", "IB"),
        punch("2026-09-09", "06:00", "OD"),
        // Clocked in and never out, then a new day: the open shift takes nothing with it.
        punch("2026-09-10", "08:00", "ID"),
        punch("2026-09-12", "09:00", "ID"),
        punch("2026-09-12", "10:30", "OD"),
        // A punch that was deleted, and eight hours of leave entered without one.
        json!({"entrytype":1,"punchtime":"2026-09-14T08:00:00-06:00","punchtype":"ID",
            "isdeleted":1}),
        json!({"entrytype":2,"punchtime":"2026-09-14T00:00:00-06:00","punchtype":"HR",
            "hours":"8.00","isdeleted":0}),
        // The evening before the period, which belongs to the one before.
        punch("2026-09-05", "22:00", "ID"),
        punch("2026-09-06", "02:00", "OD"),
    ];
    let cards = cards(&rows, "A0B1", &period(), &chicago()).unwrap();
    assert_eq!(cards.len(), 14);
    assert!(cards.iter().all(|card| card["employeeCode"] == "A0B1"));
    let text = |value: &str| json!(value);
    let full = day(&cards, "2026-09-07");
    assert_eq!(
        (&full["hours"], &full["status"]),
        (&json!(8.5), &json!("Complete"))
    );
    assert_eq!(
        shown(full),
        [
            (
                text("08:00 AM"),
                text("IN DAY"),
                text("12:00 PM"),
                text("OUT LUNCH")
            ),
            (
                text("12:30 PM"),
                text("IN LUNCH"),
                text("05:00 PM"),
                text("OUT DAY")
            ),
        ]
    );
    let night = day(&cards, "2026-09-08");
    assert_eq!(
        (&night["hours"], &night["status"]),
        (&json!(7.75), &json!("Complete"))
    );
    assert_eq!(shown(night)[1].2, "06:00 AM");
    assert_eq!(day(&cards, "2026-09-09")["status"], "No punches");
    let open = day(&cards, "2026-09-10");
    assert_eq!(
        (&open["hours"], &open["status"]),
        (&json!(0.0), &json!("Missing punch"))
    );
    assert_eq!(
        shown(open),
        [(text("08:00 AM"), text("IN DAY"), Value::Null, Value::Null)]
    );
    assert_eq!(day(&cards, "2026-09-12")["hours"], 1.5);
    let leave = day(&cards, "2026-09-14");
    assert_eq!(
        (&leave["hours"], &leave["status"]),
        (&json!(8.0), &json!("No punches"))
    );
    assert_eq!(day(&cards, "2026-09-06")["status"], "No punches");
}

#[test]
fn hours_are_counted_as_paycoms_timecard_counts_them_by_the_minute_and_pair_by_pair() {
    // Twenty minutes twice, by the minutes its clocks showed: 0.33 and 0.33, where forty minutes
    // at once are 0.67 and the seconds between them make 0.64.
    let rows = [
        punch("2026-09-07", "09:00:59", "ID"),
        punch("2026-09-07", "09:20:05", "OL"),
        punch("2026-09-07", "09:40:30", "IL"),
        punch("2026-09-07", "10:00:00", "OD"),
    ];
    let cards = cards(&rows, "A0B1", &period(), &chicago()).unwrap();
    assert_eq!(day(&cards, "2026-09-07")["hours"], 0.66);
}

#[test]
fn a_transfer_leaves_its_shift_whole_and_a_kind_not_known_leaves_only_its_day_to_review() {
    let rows = [
        // Moved to another job at noon, which clocks nobody out.
        punch("2026-09-07", "08:00", "ID"),
        punch("2026-09-07", "12:00", "TR"),
        punch("2026-09-07", "12:00", "TR"),
        punch("2026-09-07", "17:00", "OD"),
        punch("2026-09-08", "08:00", "ID"),
        punch("2026-09-08", "12:00", "ZZ"),
        punch("2026-09-08", "17:00", "OD"),
        // Past midnight, still in the evening's shift, whose end it leaves on its day.
        punch("2026-09-09", "20:00", "ID"),
        punch("2026-09-10", "00:30", "ZZ"),
        punch("2026-09-10", "04:00", "OD"),
        punch("2026-09-11", "08:00", "ID"),
        punch("2026-09-11", "16:00", "OD"),
    ];
    let cards = cards(&rows, "A0B1", &period(), &chicago()).unwrap();
    let text = |value: &str| json!(value);
    let read = |date: &str| {
        let card = day(&cards, date);
        (card["hours"].clone(), card["status"].clone())
    };
    assert_eq!(read("2026-09-07"), (json!(9.0), text("Complete")));
    assert_eq!(shown(day(&cards, "2026-09-07")).len(), 1);
    assert_eq!(read("2026-09-08"), (json!(9.0), text("Missing punch")));
    assert_eq!(
        shown(day(&cards, "2026-09-08")),
        [
            (
                text("08:00 AM"),
                text("IN DAY"),
                text("05:00 PM"),
                text("OUT DAY")
            ),
            (text("12:00 PM"), Value::Null, Value::Null, Value::Null),
        ]
    );
    assert_eq!(read("2026-09-09"), (json!(8.0), text("Missing punch")));
    assert_eq!(read("2026-09-10"), (json!(0.0), text("No punches")));
    assert_eq!(read("2026-09-11"), (json!(8.0), text("Complete")));
}

#[test]
fn a_punch_it_cannot_place_fails_the_read_rather_than_becoming_a_wrong_card() {
    for row in [
        // No kind, a time that isn't a clock's, one that is no time, and no type of entry.
        punch("2026-09-07", "08:00", ""),
        json!({"entrytype":1,"punchtime":1_788_786_000,"punchtype":"ID"}),
        json!({"entrytype":1,"punchtime":"yesterday","punchtype":"ID"}),
        json!({"punchtime":"2026-09-07 08:00:00","punchtype":"ID"}),
    ] {
        let refused = cards(std::slice::from_ref(&row), "A0B1", &period(), &chicago()).unwrap_err();
        assert!(refused.is(codes::API_UNREADABLE), "{row}");
    }
}

#[test]
fn a_punch_sent_as_a_clock_time_is_the_first_a_clock_change_repeats_and_none_it_skips() {
    let sent = |at: &str, kind: &str| json!({"entrytype":1,"punchtime":at,"punchtype":kind});
    // Clocks went back at 2:00 AM on November 1, so 1:30 AM came twice: the punch is the first,
    // an hour after 12:30 AM.
    let autumn = EmployeeTimecardPeriod {
        from: "2026-11-01".into(),
        to: "2026-11-14".into(),
    };
    let rows = [
        sent("2026-11-01 00:30:00", "ID"),
        sent("2026-11-01 01:30:00", "OD"),
    ];
    let read = cards(&rows, "A0B1", &autumn, &chicago()).unwrap();
    assert_eq!(day(&read, "2026-11-01")["hours"], 1.0);
    // They went forward at 2:00 AM on March 8, so no clock showed 2:30 AM.
    let spring = EmployeeTimecardPeriod {
        from: "2026-03-08".into(),
        to: "2026-03-21".into(),
    };
    let skipped = [sent("2026-03-08 02:30:00", "ID")];
    let refused = cards(&skipped, "A0B1", &spring, &chicago()).unwrap_err();
    assert!(refused.is(codes::API_UNREADABLE));
}

#[test]
fn punches_are_rounded_when_paycom_counts_more_than_a_stray_few_by_another_time() {
    // `made` punches, the first `moved` of them totalled by `counted`.
    let rounds = |moved: usize, made: usize, counted: &str| {
        let mut punches = vec![json!({"punchtime":"09:01 AM","effective":"09:01 AM"}); made];
        for punch in &mut punches[..moved] {
            punch["effective"] = json!(counted);
        }
        // Hours entered without a punch have no time to round.
        punches.push(json!({"punchtime":"","effective":"12:00 AM","hours":"8.00"}));
        rounded(&punches.iter().collect::<Vec<_>>())
    };
    for (moved, made, expected) in [
        (0, 40, false),
        (4, 40, false),
        (5, 40, true),
        // One is a stray however few there are, as when a pay period has just begun.
        (1, 4, false),
        (2, 4, true),
    ] {
        assert_eq!(
            rounds(moved, made, "09:00 AM").unwrap(),
            expected,
            "{moved}/{made}"
        );
    }
    // A few that don't say what they're counted by leave the rest to tell; as many as would
    // show rounding, or nothing but entered hours from people who punched, tell nothing.
    assert!(!rounds(4, 40, "").unwrap());
    for refused in [rounds(5, 40, ""), rounds(0, 0, "")] {
        assert!(refused.unwrap_err().is(codes::API_UNREADABLE));
    }
}

#[test]
fn an_audit_lists_its_active_punches_none_when_there_are_none_and_is_refused_in_another_shape() {
    let active = json!([{"punchtime":"09:01 AM","effective":"09:01 AM"}]);
    let answer = [json!({"eecode":"A0B1","active":active,"changed":[]})];
    assert_eq!(json!(audited(&answer).unwrap()), active);
    assert!(audited(&[]).unwrap().is_empty());
    assert!(!rounded(&[]).unwrap());
    for answer in [json!({}), json!({"active":"none"})] {
        let refused = audited(std::slice::from_ref(&answer)).unwrap_err();
        assert!(refused.is(codes::API_UNREADABLE), "{answer}");
    }
}
