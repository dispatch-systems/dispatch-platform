use super::Checks;
use serde_json::json;

#[test]
fn a_run_that_ended_is_never_waited_on_as_if_it_were_still_going() {
    let ended = |conclusion: &str| {
        let run = json!({"databaseId":7,"status":"completed","conclusion":conclusion});
        Checks::of(Some(&run)).unwrap()
    };
    assert_eq!(ended("success"), Checks::Passed);
    assert_eq!(ended("failure"), Checks::Failed(7));
    assert_eq!(ended("timed_out"), Checks::Failed(7));
    for stopped in ["cancelled", "startup_failure", "action_required", "stale"] {
        assert_eq!(ended(stopped), Checks::Stopped, "{stopped}");
    }
    let going = json!({"databaseId":7,"status":"in_progress","conclusion":""});
    assert_eq!(Checks::of(Some(&going)).unwrap(), Checks::Running);
    assert_eq!(Checks::of(None).unwrap(), Checks::Running);
}
