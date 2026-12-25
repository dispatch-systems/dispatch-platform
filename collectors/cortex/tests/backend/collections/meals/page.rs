use super::*;

// A code the collection knows ends or goes on with the read as it says. Any other is a page yet
// to settle, which is read again.
#[test]
fn a_page_scripts_failure_is_the_code_it_names_only_where_the_collection_knows_it() {
    let code = |error: &str| {
        let failed = json!({"error":error,"reason":"why"});
        let metrics = Recorder::new(&json!({}));
        evidence(failed, &metrics).unwrap_err().code
    };
    assert_eq!(code("captcha_required"), "captcha_required");
    assert_eq!(code("page_error"), "cortex_content_incomplete");
}
