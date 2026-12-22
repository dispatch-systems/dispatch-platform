//! What Dispatch Phone exposes, as a feature using it finds it: only while it's on for the
//! DSP.
use dispatch_communications_contract::{Asked, Outcome, Unready};
use dispatch_core::{db::now, testing};

#[test]
fn automated_texts_is_offered_only_while_communications_is_on() {
    testing::install(&[], &[&crate::FEATURE, &dispatch_slack::FEATURE]);
    let (_root, db, dsp) = testing::bootstrapped();
    let offered = dispatch_communications_contract::for_dsp(&db, &dsp)
        .unwrap()
        .expect("Dispatch Phone is on");
    assert_eq!(offered.phones(&db, &dsp).unwrap(), []);
    assert_eq!(offered.sms_destination("20655501"), None);
    assert_eq!(
        offered.sms_destination("(452) 555-0111").as_deref(),
        Some("+14525550111")
    );
    assert_eq!(
        offered.sms_destination("+4525550111").as_deref(),
        Some("+4525550111")
    );
    assert_eq!(
        offered.unready(&db, &dsp, "phone_none").unwrap(),
        Some(Unready::NoPhone)
    );
    let text = Asked {
        key: "run-1",
        automation: "shift-reminder",
        name: "Shift reminder",
        from: "phone_none",
        to: "(253) 555-0177",
        body: "You're on tomorrow at 9:40",
        until: now() + 60_000,
    };
    offered.ask(&db, &dsp, &text).unwrap();
    assert_eq!(
        offered
            .outcomes(&db, &dsp, "shift-reminder", &["run-1".to_owned()])
            .unwrap(),
        [("run-1".to_owned(), Outcome::Waiting)]
    );
    // One that names no number, says nothing or may wait past a day is refused.
    for refused in [
        Asked {
            to: "dispatch",
            ..text
        },
        Asked { body: " ", ..text },
        Asked {
            until: now() + 2 * 24 * 60 * 60 * 1000,
            ..text
        },
        Asked {
            key: "run 2",
            ..text
        },
    ] {
        let error = offered.ask(&db, &dsp, &refused).unwrap_err();
        assert_eq!(error.code.as_str(), "invalid_input");
    }
    let owner = testing::a_user(&db);
    db.set_feature(&dsp, "communications", false, &owner)
        .unwrap();
    assert!(
        dispatch_communications_contract::for_dsp(&db, &dsp)
            .unwrap()
            .is_none()
    );
}
