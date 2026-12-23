use super::{shown, written};
use axum::http::HeaderMap;
use serde_json::{Map, Value, json};

fn headers(of: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for (name, value) in of {
        headers.insert(*name, value.parse().unwrap());
    }
    headers
}

#[test]
fn only_a_page_someone_with_cookies_is_shown_has_its_answers() {
    let (cookie, document) = (("cookie", "session=1"), ("sec-fetch-dest", "document"));
    assert!(shown(&headers(&[cookie, document])));
    for other in [
        vec![document],
        vec![cookie],
        vec![cookie, ("sec-fetch-dest", "image")],
        vec![cookie, document, ("sec-purpose", "prefetch;prerender")],
    ] {
        assert!(!shown(&headers(&other)), "{other:?}");
    }
}

#[test]
fn answers_stay_data_whatever_they_say_and_name_only_plain_code() {
    let name = "</script><script>alert(1)</script><!--";
    let answers: Map<String, Value> = [(
        "/api/session/dsp".to_owned(),
        json!({"dsp":{"name":name},"custom":{"frontends":[
            {"url":"/assets/custom-a-12345678.js","styles":["/assets/custom-a-12345678.css"]},
            {"url":"/assets/\"><script>.js","styles":["https://elsewhere.example/a.css"]}
        ]}}),
    )]
    .into_iter()
    .collect();
    let page = written(&answers);
    assert_eq!(page.matches("<script").count(), 1);
    assert_eq!(page.matches("</script").count(), 1);
    let data = page
        .split_once(r#"id="first-answers">"#)
        .and_then(|(_, rest)| rest.strip_suffix("</script>"))
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(data).unwrap(),
        Value::Object(answers)
    );
    let code = page.split_once("<script").unwrap().0;
    assert_eq!(
        code,
        "<link rel=\"modulepreload\" href=\"/assets/custom-a-12345678.js\">\
         <link rel=\"preload\" href=\"/assets/custom-a-12345678.css\" as=\"style\">"
    );
}
