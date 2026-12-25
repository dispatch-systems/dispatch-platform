use super::*;
#[test]
fn days_and_ids_are_refused_past_their_limits() {
    let day = |value| clock::date(value).unwrap();
    // A week at most: seven days are read, an eighth or a range running backward refused.
    assert_eq!(
        days("2026-09-01", "2026-09-07", 7).unwrap(),
        (day("2026-09-01"), day("2026-09-07"))
    );
    for (from, to, code) in [
        ("2026-09-01", "2026-02-30", "invalid_date"),
        ("2026-09-02", "2026-09-01", "invalid_input"),
        ("2026-09-01", "2026-09-08", "invalid_input"),
    ] {
        assert_eq!(days(from, to, 7).unwrap_err().code, code, "{from} {to}");
    }
    // Three IDs at most, each 1 to 128 characters however many bytes they take; none is fine.
    let three: Vec<String> = (0..3).map(|n| n.to_string()).collect();
    let id = |length| "é".repeat(length);
    let refused = Some("invalid_input");
    for (asked, code) in [
        (vec![], None),
        (vec![id(128)], None),
        (three.clone(), None),
        (vec![String::new()], refused),
        (vec![id(129)], refused),
        ([three, vec![id(1)]].concat(), refused),
    ] {
        let error = ids(&asked, 3).err().map(|error| error.code);
        assert_eq!(error.as_deref(), code, "{asked:?}");
    }
}

#[test]
fn a_requests_id_has_no_colon_as_the_servers_own_keys_do() {
    let (longest, longer) = ("a".repeat(128), "a".repeat(129));
    for (id, taken) in [
        ("2f0a-day_1.b", true),
        (&longest, true),
        (&longer, false),
        ("", false),
        ("collect:one:day", false),
    ] {
        let given = serde_json::json!({ "requestId": id });
        assert_eq!(request_id(&given).is_ok(), taken, "{id}");
    }
    assert!(request_id(&serde_json::json!({})).is_err());
}

#[test]
fn a_timezone_is_one_the_database_names_written_as_it_writes_it() {
    for (zone, known) in [
        ("America/Chicago", true),
        ("US/Pacific", true),
        ("Etc/GMT+5", true),
        ("UTC", true),
        ("america/chicago", false),
        ("AMERICA/CHICAGO", false),
        ("Mars/Olympus_Mons", false),
        ("CST6", false),
    ] {
        let given = serde_json::json!({ "zone": zone });
        assert_eq!(timezone(&given, "zone").is_ok(), known, "{zone}");
    }
}

#[test]
fn a_date_is_of_a_year_days_can_be_counted_on_from() {
    for (day, taken) in [
        ("0001-01-01", true),
        ("2026-11-18", true),
        ("9000-12-31", true),
        ("9001-01-01", false),
        ("9999-12-31", false),
        ("0000-12-31", false),
        ("-9999-01-01", false),
    ] {
        assert_eq!(date(day).is_ok(), taken, "{day}");
        assert_eq!(clock::date(day).is_ok(), taken, "{day}");
    }
}
