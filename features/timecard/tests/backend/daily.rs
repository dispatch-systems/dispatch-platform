use crate::DailyTimecardPage;
use serde_json::json;

#[test]
fn a_complete_page_encodes_exactly_like_the_typed_page() {
    let page: DailyTimecardPage = serde_json::from_value(json!({
        "rows": [{
            "employeeCode": "E001", "name": "Avery Morgan", "date": "2026-09-12",
            "hours": 0, "status": "Incomplete",
            "punches": [{"in": "08:15", "out": null, "outKind": null}]
        }],
        "collectedAt": null, "available": true, "total": 1
    }))
    .unwrap();
    assert_eq!(
        serde_json::to_string(&super::complete_page(&page.timecards)).unwrap(),
        serde_json::to_string(&page).unwrap()
    );
}
