//! Captured roster requests, complete employee validation and HTTP/browser selection.
use super::{PERIOD_DAYS, collect::fallback, period_of, validate_workforce};
use crate::connection::{Driver, SEARCH};
use dispatch_core::{
    Error, Result,
    collection::{browser::http::Http, metrics::Recorder},
    db::{self, s},
    ensure,
};
use jiff::civil::Date;
use serde_json::{Value, json};
use std::{collections::BTreeSet, time::Duration};
use tokio::time::{Instant, sleep};

const API: &str = "https://time-and-attendance.paycomonline.net/api/cl/timecard-search/employees";

/// A job's roster: the provider's response, its period and its validated employees.
pub(crate) struct Roster {
    pub raw: Value,
    pub period: Value,
    pub employees: Vec<Value>,
    pub http: Option<Http>,
}

/// The current source roster wins for listed people. Known DSP-local people omitted
/// from its active-only search still receive their individual timecard reads.
pub(super) fn with_known_employees(
    mut roster: Vec<Value>,
    known: &[Value],
    period: &Value,
) -> Result<Vec<Value>> {
    let mut seen = roster
        .iter()
        .map(|employee| s(employee, "code").to_ascii_uppercase())
        .collect::<BTreeSet<_>>();
    for employee in known {
        if seen.insert(s(employee, "code").to_ascii_uppercase()) {
            let mut employee = employee.clone();
            employee["active"] = json!(false);
            roster.push(employee);
        }
    }
    validate_workforce(
        &json!({"employees":roster,"timecards":[],"from":period["start"],"to":period["end"],"collectedAt":db::iso()}),
    )?;
    Ok(roster)
}
const FIELDS: &[&str] = &[
    "allocationCategories",
    "approvalMode",
    "eeCodes",
    "endDate",
    "getCount",
    "highlighting",
    "isAdvancedFilterApplied",
    "loadTotals",
    "minWageUrl",
    "onlyBorrowedEmployees",
    "payClassCodes",
    "q",
    "selectedColumns",
    "selectedEarnings",
    "skip",
    "sortParams",
    "startDate",
    "take",
];
/// A roster Dispatch won't read from, with the check it failed logged as a fixed label:
/// the job's error alone doesn't say which.
fn refused(check: &str) -> Error {
    dispatch_core::foundation::observability::event(
        "warn",
        "paycom.roster_refused",
        json!({"check":check}),
    );
    Error::new("roster_not_complete", 409)
}
fn valid(ok: bool, check: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(refused(check)) }
}
/// Which employee codes made a roster differ: Paycom's own codes, at most a few of each kind.
fn differing(fields: Value) {
    dispatch_core::foundation::observability::event("warn", "paycom.roster_codes", fields);
}
/// A value logged in a code's place: itself when it looks like one, otherwise only its kind
/// and length, since it may be anything.
pub(super) fn shown(value: &Value) -> Value {
    match value.as_str() {
        Some(code) if code.len() <= 16 && code.bytes().all(|b| b.is_ascii_alphanumeric()) => {
            json!(code)
        }
        Some(text) => json!({"kind":"text","length":text.chars().count()}),
        None => json!({"kind":match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::Array(_) => "list",
            _ => "object",
        }}),
    }
}
fn few<'a>(codes: impl Iterator<Item = &'a String>) -> Vec<&'a String> {
    codes.take(20).collect()
}
fn codes(value: &Value, check: &str) -> Result<BTreeSet<String>> {
    let values = value.as_array().ok_or_else(|| refused(check))?;
    valid(!values.is_empty() && values.len() <= 5000, check)?;
    let mut codes = BTreeSet::new();
    for value in values {
        let code = value.as_str().unwrap_or("");
        if !(code.len() == 4 && code.bytes().all(|b| b.is_ascii_alphanumeric())) {
            differing(json!({"invalid":shown(value)}));
            return Err(refused(check));
        }
        if !codes.insert(code.to_ascii_uppercase()) {
            differing(json!({"repeated":code}));
            return Err(refused(check));
        }
    }
    Ok(codes)
}
fn date(value: &str) -> Result<Date> {
    let parsed = dispatch_core::foundation::clock::date(value)
        .map_err(|_| Error::new("invalid_period", 409))?;
    ensure(parsed.to_string() == value, "invalid_period", 409)?;
    Ok(parsed)
}
fn selected_body(body: &Value, today: Date) -> Result<(Value, Value, BTreeSet<String>)> {
    let object = body.as_object().ok_or_else(|| refused("request"))?;
    // Field names are Paycom's own, so a request that differs names what it added.
    let added = object
        .keys()
        .filter(|key| !FIELDS.contains(&key.as_str()))
        .collect::<Vec<_>>();
    if !added.is_empty() {
        dispatch_core::foundation::observability::event(
            "warn",
            "paycom.roster_request_fields",
            json!({"added":added}),
        );
    }
    valid(
        added.is_empty() && FIELDS.iter().all(|key| object.contains_key(*key)),
        "request_fields",
    )?;
    let codes = codes(&body["eeCodes"], "request_codes")?;
    valid(
        body["isAdvancedFilterApplied"].is_boolean()
            && (body["q"].is_null() || body["q"] == "")
            && body["onlyBorrowedEmployees"] == false
            && (body["skip"].is_null() || body["skip"] == 0)
            && (body["take"].is_null()
                || body["take"]
                    .as_u64()
                    .is_some_and(|n| n >= codes.len() as u64))
            && (body["getCount"].is_null() || body["getCount"] == true),
        "request_filters",
    )?;
    let start = date(s(body, "startDate"))?;
    let end = date(s(body, "endDate"))?;
    ensure(
        start.weekday() == jiff::civil::Weekday::Sunday
            && end.weekday() == jiff::civil::Weekday::Saturday
            && i64::from((end - start).get_days()) == PERIOD_DAYS - 1,
        "invalid_period",
        409,
    )?;
    let period = period_of(start, today).provider_period()?;
    let mut selected = body.clone();
    selected["startDate"] = period["start"].clone();
    selected["endDate"] = period["end"].clone();
    selected["isAdvancedFilterApplied"] = json!(false);
    selected["selectedEarnings"] = json!([]);
    selected["approvalMode"] = Value::Null;
    Ok((selected, period, codes))
}
fn employees(raw: &Value, expected: &BTreeSet<String>) -> Result<Vec<Value>> {
    let listed = codes(&raw["eeCodes"], "response_code_list")?;
    let missing = expected.difference(&listed).collect::<Vec<_>>();
    let added = listed.difference(expected).collect::<Vec<_>>();
    if !(missing.is_empty() && added.is_empty()) {
        differing(json!({"missing":few(missing.iter().copied()),
            "added":few(added.iter().copied())}));
    }
    // Paycom has no row for some people its search page asks about, such as one just hired:
    // everyone else is read without them. Anyone not asked for, or more than one in twenty
    // missing, is a different roster.
    valid(
        added.is_empty() && missing.len() * 20 <= expected.len(),
        "response_codes",
    )?;
    let rows = raw["employees"]
        .as_array()
        .ok_or_else(|| refused("response_rows"))?;
    valid(rows.len() == listed.len(), "response_rows")?;
    let mut seen = BTreeSet::new();
    let mut employees = Vec::new();
    for row in rows {
        let code = s(row, "employeeCode");
        if !(listed.contains(&code.to_ascii_uppercase()) && seen.insert(code.to_ascii_uppercase()))
        {
            differing(json!({"row":shown(&row["employeeCode"])}));
            return Err(refused("response_row_code"));
        }
        let (employee, unexpected) = employee(code, row);
        if !unexpected.is_empty() {
            dispatch_core::foundation::observability::event(
                "warn",
                "paycom.roster_row",
                json!({"employee":code,"unexpected":unexpected,"read":employee.is_some()}),
            );
        }
        employees.extend(employee);
    }
    valid(!employees.is_empty(), "response_rows")?;
    Ok(employees)
}
/// One listed employee as Dispatch keeps them, and what in their row was not as expected.
/// Nobody is read for a row with no name or that isn't active; one missing a department,
/// station or position is read with it left blank.
fn employee(code: &str, row: &Value) -> (Option<Value>, Vec<&'static str>) {
    let mut unexpected = Vec::new();
    let selections = row["allocation"]["selections"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if selections.len() != 2 {
        unexpected.push("allocation");
    }
    let mut allocation = |category: &str, department: bool, key: &str, label| {
        let value = selections
            .iter()
            .find(|v| {
                v["categoryName"] == category
                    && v["isDepartment"] == department
                    && v["code"].is_string()
                    && v["description"].is_string()
            })
            .map(|v| v[key].clone());
        if value.is_none() {
            unexpected.push(label);
        }
        value.unwrap_or_else(|| json!(""))
    };
    let department = allocation("Department", true, "description", "department");
    let station = allocation("Delivery Station Code", false, "code", "station");
    let position = if row["position"].is_string() {
        row["position"].clone()
    } else {
        unexpected.push("position");
        json!("")
    };
    let shaped = [
        "payClassCode",
        "terminalCode",
        "payType",
        "primarySupervisor",
    ]
    .iter()
    .all(|key| row[*key].is_string())
        && row["missingPunches"].is_i64()
        && [
            &row["totals"]["totalHours"],
            &row["totals"]["otHours"],
            &row["approvalPercentages"]["employee"],
            &row["approvalPercentages"]["supervisor"],
        ]
        .iter()
        .all(|number| number.as_f64().is_some_and(f64::is_finite));
    if !shaped {
        unexpected.push("fields");
    }
    let named = !s(row, "fullName").trim().is_empty();
    if !named {
        unexpected.push("name");
    }
    let active = row["eestatus"] == "A";
    if !active {
        unexpected.push("status");
    }
    let employee = (named && active).then(|| {
        json!({"code":code,"name":row["fullName"],"department":department,
            "position":position,"station":station,"active":true})
    });
    (employee, unexpected)
}
/// Paycom's pages between signing in and the roster, each by a part of its path.
const PAGES: &[&str] = &[
    "cl-login",
    "security-question",
    "two-factor",
    "client-landing",
    "cl-menu",
    "timecardsearch",
];
/// Where a page that never asked for its roster stood, and how often it asked at an address
/// like the roster's: labels alone, since its address and its text can hold anything.
fn standing(seen: &Value, asked: &Value) -> Value {
    // Without the query, which can name the page it goes on to.
    let path = s(&seen["snapshot"], "url").split(['?', '#']).next();
    let page = PAGES
        .iter()
        .find(|page| path.is_some_and(|path| path.contains(**page)));
    json!({"page":page.unwrap_or(&"other"),"state":seen["state"],"reason":seen["reason"],
        "asked":asked.as_u64()})
}
/// The roster request the search page made, sent again with the selected period.
async fn read_roster(
    http: &Http,
    url: &str,
    headers: &serde_json::Map<String, Value>,
    body: String,
) -> Result<Value> {
    let text = http
        .post(url, headers, body, Duration::from_secs(55))
        .await?;
    let value: Value = serde_json::from_str(&text).map_err(|_| refused("response"))?;
    valid(value.is_object(), "response")?;
    Ok(value)
}

impl Driver {
    /// The roster, fetched by the signed-in tab itself.
    async fn roster_in_page(&self, input: Value) -> Result<Value> {
        // Start a bounded fetch in the isolated world, then poll. No command holds
        // the browser transport for a network-length timeout.
        self.page.evaluate(&format!(r#"(()=>{{globalThis.dispatchRoster=null;(async input=>{{try{{
            const response=await fetch(input.url,{{method:'POST',credentials:'include',redirect:'error',
                cache:'no-store',headers:input.headers,body:input.body,signal:AbortSignal.timeout(55000)}});
            if(response.status!==200||!/^application\/json(?:;|$)/i.test(response.headers.get('content-type')||'')||!response.body)throw 0;
            const reader=response.body.getReader(),decoder=new TextDecoder('utf-8',{{fatal:true}});let size=0,text='';
            for(;;){{const part=await reader.read();if(part.done)break;size+=part.value.byteLength;if(size>2097152){{await reader.cancel();throw 0;}}text+=decoder.decode(part.value,{{stream:true}});}}
            text+=decoder.decode();globalThis.dispatchRoster={{ok:true,value:JSON.parse(text)}};
        }}catch{{globalThis.dispatchRoster={{ok:false}};}}}})({input});return true;}})()"#)).await?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let raw = loop {
            ensure(Instant::now() < deadline, "provider_timeout", 504)?;
            let value = self.page.evaluate("globalThis.dispatchRoster").await?;
            if !value.is_null() {
                ensure(value["ok"] == true, "provider_unavailable", 502)?;
                break value["value"].clone();
            }
            sleep(Duration::from_millis(200)).await;
        };
        self.page
            .evaluate("delete globalThis.dispatchRoster")
            .await?;
        Ok(raw)
    }
    /// Logs where the page stands once it hasn't asked for the roster in time.
    async fn note_unasked(&self, api: &str) {
        let seen = self
            .script(json!({"action":"observe","phase":"observation"}))
            .await;
        let asked = self
            .page
            .evaluate(&format!(
                "performance.getEntriesByType('resource').filter(e=>e.name.startsWith({})).length",
                json!(api)
            ))
            .await;
        dispatch_core::foundation::observability::event(
            "warn",
            "paycom.roster_unasked",
            match seen {
                Ok(seen) => standing(&seen, &asked.unwrap_or_default()),
                Err(error) => json!({"page":"unread","error":error.code}),
            },
        );
    }
    /// The roster for the selected period, read the way the search page reads it,
    /// with a session for plain HTTP when `http` allows one and it works.
    pub(crate) async fn roster(
        &mut self,
        timezone: &str,
        selected_date: Option<Date>,
        http: bool,
        metrics: &Recorder,
    ) -> Result<Roster> {
        self.new_page().await?;
        let api = if self.fixture {
            format!("{}/api/cl/timecard-search/employees", self.origin)
        } else {
            API.into()
        };
        self.page
            .command(
                "Fetch.enable",
                json!({"patterns":[{"urlPattern":api,"requestStage":"Request"}]}),
            )
            .await?;
        self.navigate(SEARCH).await?;
        let deadline = Instant::now() + Duration::from_secs(60);
        let observed = loop {
            if Instant::now() >= deadline {
                self.note_unasked(&api).await;
                return Err(Error::new("provider_timeout", 504));
            }
            let event = self.browser.event(&self.page.id).await?;
            if event.is_null() {
                continue;
            }
            self.page
                .command(
                    "Fetch.continueRequest",
                    json!({"requestId":event["requestId"]}),
                )
                .await?;
            if event["request"]["url"] == api && event["request"]["method"] == "POST" {
                break event["request"].clone();
            }
        };
        self.page.command("Fetch.disable", json!({})).await?;
        let zone = dispatch_core::foundation::clock::zone(timezone)?;
        let body: Value =
            serde_json::from_str(s(&observed, "postData")).map_err(|_| refused("request"))?;
        let (body, period, codes) = selected_body(
            &body,
            selected_date.unwrap_or_else(|| dispatch_core::foundation::clock::today(&zone)),
        )?;
        let mut headers = serde_json::Map::new();
        if let Some(values) = observed["headers"].as_object() {
            for (key, value) in values {
                if [
                    "accept",
                    "authorization",
                    "content-type",
                    "x-xsrf-token",
                    "x-csrf-token",
                    "x-requested-with",
                ]
                .contains(&key.to_ascii_lowercase().as_str())
                {
                    headers.insert(key.clone(), value.clone());
                }
            }
        }
        // The first attempt reads over plain HTTP from here once the browser has signed
        // in and the roster shows the session works; a retry reads as it always has.
        let mut reader = None;
        let mut raw = None;
        if http {
            match Http::signed_in(&self.browser, &self.origin, &crate::HOSTS).await {
                Ok(client) => match read_roster(&client, &api, &headers, body.to_string()).await {
                    Ok(value) => {
                        raw = Some(value);
                        reader = Some(client);
                    }
                    Err(error) => fallback(metrics, "roster", &error.code),
                },
                Err(error) => fallback(metrics, "session", &error.code),
            }
        }
        let raw = match raw {
            Some(raw) => raw,
            None => {
                self.roster_in_page(json!({"url":api,"body":body.to_string(),"headers":headers}))
                    .await?
            }
        };
        let employees = employees(&raw, &codes)?;
        Ok(Roster {
            raw,
            period,
            employees,
            http: reader,
        })
    }
}

#[cfg(test)]
#[path = "../../tests/backend/collections/timecards/roster.rs"]
mod tests;
