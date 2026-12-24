//! An automation's day: nothing before its time; then the schedule read again, and a text asked
//! for everyone on a published shift tomorrow, once each, with whom it couldn't write to kept;
//! skipped, with why, when the schedule isn't read in time, it's switched off meanwhile, its time
//! is found too late or its phone is one the DSP has no more; and
//! never owed for a time that passed before it was switched on.
use super::*;
use crate::api::types::{Covers, Options};
use crate::backend::{
    storage::{READING, Written},
    support::{DESK, driver, know, reads, schedule, shift, started, texts, unreadable},
    templates::{NEXT_WEEK, SHIFT_REMINDER, THIS_WEEK, day_name},
};
use dispatch_core::Changes;
use dispatch_shifts_contract::Kind;

const MINUTE: i64 = 60 * 1000;

/// When the DSP's automations set to 18:00 send today, and tomorrow there.
async fn six(state: &Arc<State>, dsp: &str) -> (i64, Date) {
    let dsp = dsp.to_owned();
    state
        .read(move |db| {
            let zone = zone(db, &dsp)?;
            let today = clock::day(&zone, now());
            Ok((sends_at(&zone, today, "18:00")?, day_after(today)?))
        })
        .await
        .unwrap()
}
/// A Shift reminder at 18:00 from the DSP's phone, on since `since`.
async fn reminder(state: &Arc<State>, dsp: &str, since: i64) -> Automation {
    reminder_from(state, dsp, DESK, since).await
}
/// One from the phone `phone`.
async fn reminder_from(state: &Arc<State>, dsp: &str, phone: &str, since: i64) -> Automation {
    let written = Written {
        options: Default::default(),
        name: SHIFT_REMINDER.name.into(),
        enabled: true,
        send_at: "18:00".into(),
        backups: false,
        phone: phone.into(),
        message: SHIFT_REMINDER.message.into(),
    };
    let dsp = dsp.to_owned();
    state
        .write(Changes::Everything, move |db| {
            db.add_automation(&dsp, SHIFT_REMINDER.id, &written, "owner", since)
        })
        .await
        .unwrap()
}
/// The automation's run today, and whom it wrote to.
async fn ran(state: &Arc<State>, dsp: &str, automation: &str) -> Option<(Run, Vec<Text>)> {
    let (dsp, automation) = (dsp.to_owned(), automation.to_owned());
    state
        .read(move |db| {
            let Some(run) = db.automation_runs(&dsp, &automation, 1)?.pop() else {
                return Ok(None);
            };
            let texts = db.automation_texts(&dsp, &run.id)?;
            Ok(Some((run, texts)))
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn recipients_follow_the_next_send_when_todays_time_has_passed() {
    use crate::api::types::Options;
    use crate::backend::reading::{Timing, preview};
    let (_root, state, dsp) = started();
    let shared = state.clone();
    state
        .read(move |db| {
            let read = |send_at: &str| {
                preview(
                    db,
                    &shared,
                    &dsp,
                    "Hi",
                    false,
                    Timing {
                        id: "",
                        template: SHIFT_REMINDER.id,
                        send_at,
                        weekday: 5,
                    },
                    &Options::default(),
                )
            };
            let manual = read("")?;
            let scheduled = read("00:00")?;
            assert_eq!(
                scheduled.day,
                day_after(clock::date(&manual.day)?)?.to_string()
            );
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn at_its_time_the_schedule_is_read_again_then_everyone_on_tomorrow_is_asked_a_text_once() {
    let (_root, state, dsp) = started();
    let (time, tomorrow) = six(&state, &dsp).await;
    let mut old = driver("OLD", "Fran Lee", "F0", Some("+12065550118"));
    old.role = dispatch_core::manifest::people::PersonRole::Offboarded;
    know(
        &state,
        &dsp,
        vec![
            old,
            driver("FL", "Fran Lee", "F1", Some("(206) 555-0118")),
            driver("GG", "Gale Green", "G1", Some("20655501")),
            driver("HB", "Harper Bell", "H1", Some("2065550119")),
            driver("JB", "Jamie Bell", "J1", Some("2065550119")),
            driver("AB", "Aisha Bello", "A1", Some("(206) 555-0111")),
            driver("BC", "Ben Cole", "B2", Some("(206) 555-0112")),
            driver("ED", "Eli Dunn", "E5", None),
        ],
    );
    let shifts = vec![
        shift("A1", "Bello, Aisha", Kind::Working, 620, true),
        shift("B2", "Cole, Ben", Kind::Backup, 640, true),
        shift("C3", "Cy Hale", Kind::Working, 660, false),
        shift("D4", "Dana Fox", Kind::Working, 680, true),
        shift("E5", "Dunn, Eli", Kind::Working, 690, true),
        shift("A1", "Bello, Aisha", Kind::Working, 700, true),
        shift("F1", "Fran Lee", Kind::Working, 710, true),
        shift("G1", "Gale Green", Kind::Working, 720, true),
        shift("H1", "Harper Bell", Kind::Working, 730, true),
    ];
    schedule(
        &dsp,
        &tomorrow.to_string(),
        time - 60 * MINUTE,
        shifts.clone(),
    );
    let automation = reminder(&state, &dsp, time - 60 * MINUTE).await;

    running(&state, &dsp, time - MINUTE).await.unwrap();
    assert_eq!(ran(&state, &dsp, &automation.id).await, None);

    // At its time the schedule is read again first, and nobody written to on the old one.
    running(&state, &dsp, time).await.unwrap();
    running(&state, &dsp, time + MINUTE).await.unwrap();
    let (run, written) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!((run.status.as_str(), written.len()), (READING, 0));
    assert_eq!(reads(&dsp), std::slice::from_ref(&run.id));
    assert!(texts(&dsp).is_empty());
    // Until then nothing is owed, so a pass leaves every page its turn.
    let of = dsp.clone();
    let waiting = state.read(move |db| owed(db, &of, time + MINUTE)).await;
    assert!(waiting.unwrap().reading.is_empty());

    // Read since, it's sent: to those on a published shift, each once by their earliest, backups
    // left out, and those with no number kept as that.
    schedule(&dsp, &tomorrow.to_string(), time + MINUTE, shifts);
    running(&state, &dsp, time + 2 * MINUTE).await.unwrap();
    running(&state, &dsp, time + 3 * MINUTE).await.unwrap();
    let (run, written) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!(run.status, SENT);
    let body = format!(
        "Hi Aisha, you're scheduled tomorrow, {}. Your shift starts at 10:20 AM.",
        day_name(tomorrow)
    );
    assert_eq!(
        texts(&dsp),
        [(
            format!("{}_0", run.id),
            "Shift reminder".to_owned(),
            "(206) 555-0111".to_owned(),
            body
        )]
    );
    let kept = |text: &Text| (text.name.clone(), text.left_out.clone());
    assert_eq!(
        written.iter().map(kept).collect::<Vec<_>>(),
        [
            ("Aisha Bello".to_owned(), None),
            ("Dana Fox".to_owned(), Some("no_profile".to_owned())),
            ("Eli Dunn".to_owned(), Some("no_number".to_owned())),
            ("Fran Lee".to_owned(), Some("offboarded_number".to_owned())),
            ("Gale Green".to_owned(), Some("invalid_number".to_owned())),
            ("Harper Bell".to_owned(), Some("shared_number".to_owned())),
        ]
    );
    assert_eq!(reads(&dsp).len(), 1);
}

#[tokio::test]
async fn a_run_whose_schedule_isnt_read_in_time_is_skipped_and_says_why() {
    let (_root, state, dsp) = started();
    let (time, tomorrow) = six(&state, &dsp).await;
    let on = vec![shift("A1", "Aisha Bello", Kind::Working, 620, true)];
    schedule(&dsp, &tomorrow.to_string(), time - MINUTE, on);
    let automation = reminder(&state, &dsp, time - 60 * MINUTE).await;
    running(&state, &dsp, time).await.unwrap();
    // It writes to nobody, so it needs nobody read.
    unreadable(&dsp);
    running(&state, &dsp, time + READ_WAIT_MS + MINUTE)
        .await
        .unwrap();
    let (run, written) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!(
        (run.status.as_str(), run.reason.as_deref(), written.len()),
        (SKIPPED, Some("schedule_not_read"), 0)
    );
    assert!(texts(&dsp).is_empty());
}

#[tokio::test]
async fn a_run_switched_off_while_the_schedule_is_read_is_skipped_and_writes_to_nobody() {
    let (_root, state, dsp) = started();
    let (time, tomorrow) = six(&state, &dsp).await;
    know(
        &state,
        &dsp,
        vec![driver("AB", "Aisha Bello", "A1", Some("(206) 555-0111"))],
    );
    let on = vec![shift("A1", "Bello, Aisha", Kind::Working, 620, true)];
    schedule(&dsp, &tomorrow.to_string(), time - MINUTE, on.clone());
    let automation = reminder(&state, &dsp, time - 60 * MINUTE).await;
    running(&state, &dsp, time).await.unwrap();

    let (of, id) = (dsp.clone(), automation.id.clone());
    let off = Written {
        options: Default::default(),
        name: automation.name.clone(),
        enabled: false,
        send_at: automation.send_at.clone(),
        backups: automation.backups,
        phone: automation.phone.clone(),
        message: automation.message.clone(),
    };
    state
        .write(Changes::Everything, move |db| {
            db.change_automation(&of, &id, &off, time + MINUTE)
        })
        .await
        .unwrap();
    schedule(&dsp, &tomorrow.to_string(), time + MINUTE, on);
    running(&state, &dsp, time + 2 * MINUTE).await.unwrap();
    let (run, written) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!(
        (run.status.as_str(), run.reason.as_deref(), written.len()),
        (SKIPPED, Some("turned_off"), 0)
    );
    assert!(texts(&dsp).is_empty());
}

#[tokio::test]
async fn a_run_from_a_phone_the_dsp_has_no_more_is_skipped_before_the_schedule_is_read() {
    let (_root, state, dsp) = started();
    let (time, _) = six(&state, &dsp).await;
    let automation = reminder_from(&state, &dsp, "phone_gone", time - 60 * MINUTE).await;
    running(&state, &dsp, time).await.unwrap();
    let (run, _) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!(
        (run.status.as_str(), run.reason.as_deref()),
        (SKIPPED, Some("no_phone"))
    );
    assert!(reads(&dsp).is_empty());
}

#[tokio::test]
async fn a_time_found_too_late_is_skipped_as_missed_and_one_passed_before_it_was_on_isnt_owed() {
    let (_root, state, dsp) = started();
    let (time, _) = six(&state, &dsp).await;
    let late = time + LATEST_START_MS + MINUTE;
    let before = reminder(&state, &dsp, time - 60 * MINUTE).await;
    let after = reminder(&state, &dsp, time + MINUTE).await;
    running(&state, &dsp, late).await.unwrap();
    let (run, _) = ran(&state, &dsp, &before.id).await.unwrap();
    assert_eq!(
        (run.status.as_str(), run.reason.as_deref()),
        (SKIPPED, Some("missed"))
    );
    assert_eq!(ran(&state, &dsp, &after.id).await, None);
    assert!(reads(&dsp).is_empty());
}

#[tokio::test]
async fn weekly_waits_for_seven_fresh_days_and_sends_one_personal_schedule() {
    let (_root, state, dsp) = started();
    let (time, tomorrow) = six(&state, &dsp).await;
    let today = tomorrow - 1.day();
    let first = Period::of(today, Covers::NextWeek).first;
    assert_eq!(first.weekday(), jiff::civil::Weekday::Sunday);
    assert!(first > today && first <= today + 7.days());
    know(
        &state,
        &dsp,
        vec![driver("AB", "Aisha Bello", "A1", Some("(206) 555-0111"))],
    );
    let options = Options {
        weekday: today.weekday().to_sunday_zero_offset() as u8,
        names: true,
        days_off: true,
        ..Default::default()
    };
    let written = Written {
        name: NEXT_WEEK.name.into(),
        enabled: true,
        send_at: "18:00".into(),
        backups: true,
        phone: DESK.into(),
        message: NEXT_WEEK.message.into(),
        options,
    };
    let of = dsp.clone();
    let automation = state
        .write(Changes::Everything, move |db| {
            db.add_automation(&of, NEXT_WEEK.id, &written, "owner", time - MINUTE)
        })
        .await
        .unwrap();
    running(&state, &dsp, time).await.unwrap();
    for n in 0..6 {
        let shifts = if n == 0 {
            vec![
                shift("A1", "Aisha", Kind::Working, 620, true),
                shift("A1", "Aisha", Kind::Working, 720, true),
            ]
        } else {
            vec![]
        };
        schedule(&dsp, &(first + n.days()).to_string(), time + MINUTE, shifts);
    }
    running(&state, &dsp, time + MINUTE).await.unwrap();
    assert!(texts(&dsp).is_empty());
    schedule(
        &dsp,
        &(first + 6.days()).to_string(),
        time + MINUTE,
        vec![shift("A1", "Aisha", Kind::Backup, 600, true)],
    );
    running(&state, &dsp, time + 2 * MINUTE).await.unwrap();
    running(&state, &dsp, time + 3 * MINUTE).await.unwrap();
    assert_eq!(texts(&dsp).len(), 1);
    let body = &texts(&dsp)[0].3;
    assert!(body.contains("10:20 AM - Morning") && body.contains("12:00 PM - Morning"));
    assert!(body.contains("10:00 AM - Morning (Backup)"));
    assert_eq!(body.matches(" - Off").count(), 5);
    assert!(!on_day(&automation, tomorrow));
}

/// A This week's schedule on since just before 07:00 on `day`, its weekday, listing days off,
/// with when it sends that day.
async fn this_week(state: &Arc<State>, dsp: &str, day: Date) -> i64 {
    know(
        state,
        dsp,
        vec![driver("AB", "Aisha Bello", "A1", Some("(206) 555-0111"))],
    );
    let written = Written {
        name: THIS_WEEK.name.into(),
        enabled: true,
        send_at: "07:00".into(),
        backups: false,
        phone: DESK.into(),
        message: "{week_dates}\n{weekly_schedule}".into(),
        options: Options {
            weekday: day.weekday().to_sunday_zero_offset() as u8,
            days_off: true,
            ..Default::default()
        },
    };
    let dsp = dsp.to_owned();
    state
        .write(Changes::Everything, move |db| {
            let time = sends_at(&zone(db, &dsp)?, day, "07:00")?;
            db.add_automation(&dsp, THIS_WEEK.id, &written, "owner", time - MINUTE)?;
            Ok(time)
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn this_week_waits_for_the_days_left_and_lists_today_through_saturday() {
    let (_root, state, dsp) = started();
    let wednesday = jiff::civil::date(2026, 12, 23);
    let time = this_week(&state, &dsp, wednesday).await;
    running(&state, &dsp, time).await.unwrap();
    let working = |start| vec![shift("A1", "Aisha", Kind::Working, start, true)];
    // Sunday through Tuesday are never read: the week's days already gone aren't waited for.
    schedule(&dsp, "2026-12-23", time + MINUTE, working(620));
    schedule(&dsp, "2026-12-24", time + MINUTE, vec![]);
    schedule(&dsp, "2026-12-25", time + MINUTE, vec![]);
    running(&state, &dsp, time + MINUTE).await.unwrap();
    assert!(texts(&dsp).is_empty());
    schedule(&dsp, "2026-12-26", time + MINUTE, working(600));
    schedule(&dsp, "2026-12-27", time + MINUTE, working(540));
    running(&state, &dsp, time + 2 * MINUTE).await.unwrap();
    let bodies: Vec<_> = texts(&dsp).into_iter().map(|text| text.3).collect();
    assert_eq!(
        bodies,
        ["Dec 23 - Dec 26\nWed 23 - 10:20 AM\nThu 24 - Off\nFri 25 - Off\nSat 26 - 10:00 AM"]
    );
}

#[tokio::test]
async fn this_week_sent_on_saturday_is_still_a_schedule_of_that_one_day() {
    let (_root, state, dsp) = started();
    let time = this_week(&state, &dsp, jiff::civil::date(2026, 12, 26)).await;
    running(&state, &dsp, time).await.unwrap();
    let shifts = vec![shift("A1", "Aisha", Kind::Working, 600, true)];
    schedule(&dsp, "2026-12-26", time + MINUTE, shifts);
    running(&state, &dsp, time + MINUTE).await.unwrap();
    let bodies: Vec<_> = texts(&dsp).into_iter().map(|text| text.3).collect();
    assert_eq!(bodies, ["Dec 26\nSat 26 - 10:00 AM"]);
}

#[tokio::test]
async fn one_saved_as_weekly_schedule_takes_its_templates_new_name() {
    let (_root, state, dsp) = started();
    let written = Written {
        options: Default::default(),
        name: "Weekly schedule".into(),
        enabled: false,
        send_at: "18:00".into(),
        backups: false,
        phone: DESK.into(),
        message: NEXT_WEEK.message.into(),
    };
    let names = state
        .write(Changes::Everything, move |db| {
            let weekly = db.add_automation(&dsp, NEXT_WEEK.id, &written, "owner", 0)?;
            let other = db.add_automation(&dsp, SHIFT_REMINDER.id, &written, "owner", 0)?;
            crate::backend::storage::rename_weekly(&*db.dsp(&dsp)?)?;
            Ok((
                db.automation(&dsp, &weekly.id)?.name,
                db.automation(&dsp, &other.id)?.name,
            ))
        })
        .await
        .unwrap();
    assert_eq!(
        names,
        ("Next week's schedule".into(), "Weekly schedule".into())
    );
}

#[tokio::test]
async fn one_of_a_template_this_version_doesnt_know_never_runs() {
    let (_root, state, dsp) = started();
    let (time, _) = six(&state, &dsp).await;
    let written = Written {
        options: Default::default(),
        name: "From a newer version".into(),
        enabled: true,
        send_at: "18:00".into(),
        backups: false,
        phone: DESK.into(),
        message: SHIFT_REMINDER.message.into(),
    };
    let of = dsp.clone();
    let made = state
        .write(Changes::Everything, move |db| {
            db.add_automation(
                &of,
                "from_a_newer_version",
                &written,
                "owner",
                time - MINUTE,
            )
        })
        .await
        .unwrap();
    running(&state, &dsp, time).await.unwrap();
    assert_eq!(ran(&state, &dsp, &made.id).await, None);
    assert!(reads(&dsp).is_empty());
}

#[tokio::test]
async fn a_pinned_number_tracks_the_sms_address_across_format_changes() {
    let (_root, state, dsp) = started();
    let (at, tomorrow) = six(&state, &dsp).await;
    schedule(
        &dsp,
        &tomorrow.to_string(),
        at,
        vec![shift("A1", "Aisha", Kind::Working, 620, true)],
    );
    let contacts = async |phones: &[&str], former: Option<&str>| {
        let mut person = driver("AB", "Aisha Bello", "A1", None);
        person.phones = phones.iter().map(|number| number.to_string()).collect();
        let mut old = driver("OLD", "Aisha Bello", "A0", former);
        old.role = dispatch_core::manifest::people::PersonRole::Offboarded;
        know(&state, &dsp, vec![person, old]);
        let (shared, of) = (state.clone(), dsp.clone());
        state
            .read(move |db| {
                let period = Period::of(tomorrow - 1.day(), Covers::Tomorrow);
                let audience =
                    audience::scheduled(db, &shared, &of, period, 0, false, &Default::default())?
                        .unwrap();
                Ok(audience.people.into_iter().next().unwrap().sms)
            })
            .await
            .unwrap()
    };
    let original = contacts(&["(452) 555-0111"], None).await.available;
    assert_eq!(original[0].0.label, "••• 0111");
    let choices = contacts(&["+14525550111", "+4525550111", "(206) 555-0111"], None)
        .await
        .available;
    assert_eq!(original[0].0.id, choices[0].0.id);
    assert_ne!(original[0].0.id, choices[1].0.id);
    assert_eq!(choices[0].0.label, "+1 ••• 0111 · Phone 1");
    assert_eq!(choices[1].0.label, "International ••• 0111 · Phone 2");
    assert_eq!(choices[2].0.label, "+1 ••• 0111 · Phone 3");

    let pinned = &original[0].0.id;
    let other = "(206) 555-0111";
    let shared = contacts(&["+14525550111", other], Some("4525550111")).await;
    assert_eq!(shared.available.len(), 1);
    assert_eq!(shared.selected("").unwrap().1, other);
    assert_eq!(shared.selected(pinned).unwrap_err(), "offboarded_number");
    let removed = contacts(&[other], Some(other)).await;
    assert_eq!(removed.selected("").unwrap_err(), "offboarded_number");
    assert_eq!(removed.selected(pinned).unwrap_err(), "number_changed");
}

#[tokio::test]
async fn slack_first_only_falls_back_for_an_unmatched_driver_and_respects_a_pinned_number() {
    use crate::api::types::{Destination, Method, Options, Override};
    let (_root, state, dsp) = started();
    let (time, tomorrow) = six(&state, &dsp).await;
    let mut matched = driver("AB", "Aisha Bello", "A1", Some("(206) 555-0111"));
    matched
        .ids
        .insert(crate::backend::support::CHAT, vec!["T1:U1".into()]);
    let mut other = driver("CD", "Casey Doe", "C3", Some("(206) 555-0113"));
    other.phones.insert(0, "20655501".into());
    other.phones.push("+12065550114".into());
    other.phones.push("(206) 555-0114".into());
    let mut fallback = driver("BC", "Ben Cole", "B2", Some("(206) 555-0112"));
    fallback.phones.insert(0, "20655502".into());
    know(&state, &dsp, vec![matched, fallback, other]);
    let publish = |at| {
        schedule(
            &dsp,
            &tomorrow.to_string(),
            at,
            ["A1", "B2", "C3"]
                .into_iter()
                .map(|id| shift(id, id, Kind::Working, 620, true))
                .collect(),
        );
    };
    publish(time - MINUTE);
    let (shared, of) = (state.clone(), dsp.clone());
    let contacts = state
        .read(move |db| {
            let preview = crate::backend::reading::preview(
                db,
                &shared,
                &of,
                "",
                false,
                crate::backend::reading::Timing {
                    template: SHIFT_REMINDER.id,
                    id: "",
                    send_at: "",
                    weekday: 5,
                },
                &Options::default(),
            )?;
            Ok(preview
                .people
                .into_iter()
                .find(|p| p.code.as_deref() == Some("CD"))
                .unwrap()
                .numbers)
        })
        .await
        .unwrap();
    assert_eq!(contacts.len(), 2);
    let pinned = contacts.iter().find(|c| c.label.ends_with("0114")).unwrap();
    assert_ne!(pinned.id, crypto::sha(format!("{dsp}:2065550114")));
    let delivery = Destination {
        method: Method::Fallback,
        team: "T1".into(),
        sender: "Scheduling".into(),
        phone: DESK.into(),
        ..Default::default()
    };
    let custom = Destination {
        number: pinned.id.clone(),
        phone: DESK.into(),
        ..Default::default()
    };
    let options = Options {
        delivery,
        overrides: vec![Override {
            code: "CD".into(),
            delivery: custom,
        }],
        ..Default::default()
    };
    let written = Written {
        name: SHIFT_REMINDER.name.into(),
        enabled: true,
        send_at: "18:00".into(),
        backups: false,
        phone: DESK.into(),
        message: "Hi {first_name}".into(),
        options,
    };
    let of = dsp.clone();
    let automation = state
        .write(Changes::Everything, move |db| {
            db.add_automation(&of, SHIFT_REMINDER.id, &written, "owner", time - MINUTE)
        })
        .await
        .unwrap();
    running(&state, &dsp, time).await.unwrap();
    publish(time + MINUTE);
    running(&state, &dsp, time + MINUTE).await.unwrap();
    let (_, kept) = ran(&state, &dsp, &automation.id).await.unwrap();
    assert_eq!(
        kept.iter().map(|t| t.channel.as_str()).collect::<Vec<_>>(),
        ["slack", "fallback", "sms"]
    );
    let got = texts(&dsp);
    assert_eq!(got[0].1, "Scheduling");
    assert_eq!(
        got.iter().map(|t| t.2.as_str()).collect::<Vec<_>>(),
        ["T1:U1", "(206) 555-0112", "+12065550114"]
    );

    // A channel only a newer version knows, found after a rollback, reads as a text.
    let of = dsp.clone();
    state
        .write(Changes::Everything, move |db| {
            db.dsp(&of)?
                .exec("UPDATE automations_texts SET channel='pigeon'", [])?;
            Ok(())
        })
        .await
        .unwrap();
    let (_, kept) = ran(&state, &dsp, &automation.id).await.unwrap();
    let channels: Vec<_> = kept.iter().map(|t| t.channel).collect();
    assert_eq!(channels, [Channel::Sms; 3]);
}
