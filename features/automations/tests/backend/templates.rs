//! How a message is written out for a person.
use super::*;

#[test]
fn a_message_is_written_with_each_word_it_knows_and_a_time_as_a_clock_shows_it() {
    let words = Words {
        week_dates: String::new(),
        weekly_schedule: String::new(),
        first_name: first_name("Aisha Bello"),
        day: day_name(jiff::civil::date(2026, 12, 10)),
        shift_start: time_of_day(620),
        shift_name: "Morning".into(),
    };
    let message = "Hi {first_name}, {day} at {shift_start} ({shift_name}). {van} {";
    assert_eq!(
        written(message, &words),
        "Hi Aisha, Thursday at 10:20 AM (Morning). {van} {"
    );
    assert_eq!(
        [0, 719, 720, 1439].map(time_of_day),
        ["12:00 AM", "11:59 AM", "12:00 PM", "11:59 PM"]
    );
    assert_eq!(minutes("18:05").unwrap(), 1085);
    for refused in ["24:00", "6:00", "18:60", "1800", "ab:cd"] {
        assert_eq!(minutes(refused).unwrap_err().code.as_str(), "invalid_input");
    }
}
