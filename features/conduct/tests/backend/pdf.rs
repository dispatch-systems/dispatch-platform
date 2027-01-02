//! Read the actual PDF back with a different library, including its text-to-Unicode maps.
use super::{Response, render};
use crate::{ConductFinalKind, ConductTier, ConductWriteup, ConductWriteupRow};
use lopdf::{Document, content::Content};

fn notice() -> ConductWriteup {
    ConductWriteup {
        row: ConductWriteupRow {
            id: "writeup".into(),
            person: "driver".into(),
            person_name: "Zoë Núñez".into(),
            category_id: "tardies".into(),
            tier: ConductTier::Final,
            final_kind: Some(ConductFinalKind::Suspension),
            suspension: Some("2 day".into()),
            written_on: "2026-11-01".into(),
            supervisor_name: "Casey O’Brien".into(),
            supervisor: None,
            signed_on: None,
            refused_on: None,
            electronic: false,
            signed_by_name: None,
            signed_by: None,
            supervisor_id: "supervisor".into(),
            signed_by_id: None,
            has_copy: false,
            revision: 1,
        },
        statement: "Arrived after the scheduled start.".into(),
        prior: "Discussed on Friday.".into(),
        plan: "Call before the shift.".into(),
        investigation_added: false,
    }
}

fn response() -> Response<'static> {
    Response {
        day: "2026-11-03",
        at: "2026-11-04T04:21:00Z",
        channel: "Text message",
        comments: "My note (late) \\ endstream /JavaScript",
        typed: "Zoë N.",
        strokes: &[],
        refused: false,
    }
}

fn read(w: &ConductWriteup, response: Option<&Response<'_>>) -> (Document, String) {
    let bytes = render(w, response).unwrap();
    let pdf = Document::load_mem(&bytes).unwrap();
    let pages = pdf.get_pages().into_keys().collect::<Vec<_>>();
    let text = pdf.extract_text(&pages).unwrap();
    (pdf, text)
}

#[test]
fn the_paper_and_the_typed_copy_keep_the_notice_and_only_the_copy_has_a_response() {
    let w = notice();
    let r = response();
    for response in [None, Some(&r)] {
        let (pdf, text) = read(&w, response);
        assert_eq!(pdf.get_pages().len(), 1);
        for field in [
            "Zoë Núñez",
            "Casey O’Brien",
            "11/01/2026",
            "w/ 2 day suspension",
            &w.statement,
            &w.prior,
            &w.plan,
            "termination of employment",
            "Employee Signature",
        ] {
            assert!(text.contains(field), "missing {field:?} in {text}");
        }
        for field in [r.typed, "11/03/2026", r.at, r.channel, r.comments] {
            assert_eq!(
                text.contains(field),
                response.is_some(),
                "{field:?} in {text}"
            );
        }
        assert!(!pdf.catalog().unwrap().has(b"OpenAction"));
        assert!(!text.contains("Refused to Sign"));
    }
}

/// Connected segments, including the form's tier boxes. Its ruled lines are single segments.
fn ink(pdf: &Document) -> usize {
    let content = Content::decode(&pdf.get_page_content(pdf.get_pages()[&1])).unwrap();
    content
        .operations
        .windows(2)
        .filter(|ops| ops[0].operator == "l" && ops[1].operator == "l")
        .count()
}

#[test]
fn a_refusal_keeps_the_record_but_never_marks_or_acknowledges_for_the_employee() {
    let w = notice();
    let printed = ink(&read(&w, None).0);
    let missing = Response {
        typed: "",
        ..response()
    };
    assert!(render(&w, Some(&missing)).is_err());
    let strokes = [
        vec![[1, 80], [90, 5], [130, 92], [210, 35]],
        vec![[152, 51], [283, 23]],
    ];
    let mut r = Response {
        strokes: &strokes,
        typed: "",
        ..response()
    };
    let (drawn, text) = read(&w, Some(&r));
    assert!(ink(&drawn) > printed);
    assert!(text.contains("Employee Signature") && text.contains("Drawn signature"));

    r.refused = true;
    r.typed = "Must not appear";
    let (refused, text) = read(&w, Some(&r));
    assert_eq!(ink(&refused), printed);
    for field in ["Refused to Sign", "11/03/2026", r.at, r.channel] {
        assert!(text.contains(field), "missing {field:?} in {text}");
    }
    for field in ["Employee Signature", "I have received", r.typed] {
        assert!(!text.contains(field));
    }
}

#[test]
fn long_unbroken_answers_continue_before_the_response_without_losing_characters() {
    let mut w = notice();
    w.row.person_name = "王晓明".into();
    w.row.final_kind = Some(ConductFinalKind::Investigation);
    w.row.suspension = None;
    w.statement = "É".repeat(4000);
    w.prior = "Earlier\nDiscussion with سلام".into();
    let r = Response {
        typed: "Avery Montgomery Villanueva",
        ..response()
    };
    let (pdf, text) = read(&w, Some(&r));
    assert!(pdf.get_pages().len() > 1);
    assert!(text.contains("王晓明"));
    assert!(text.contains("pending further investigation"));
    assert!(text.contains("Earlier") && text.contains("Discussion with"));
    assert_eq!(text.matches('É').count(), 4000);
    let last = pdf.extract_text(&[pdf.get_pages().len() as u32]).unwrap();
    assert!(last.contains(r.typed) && last.contains(r.at), "{last}");
}
