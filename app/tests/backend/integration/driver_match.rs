//! Driver Match: every ID the collections hold gets one person's code, certain names join
//! on their own, and the rest wait for a decision that merges, splits or keeps apart.
use crate::pass;
use dispatch_core::testing as common;
use dispatch_core::{
    accounts::{Account, Auth, Context},
    db::{Store, s},
    manifest::{
        Collector,
        people::{self, Source},
    },
    server::startup,
};
use dispatch_cortex::{associates, discovery::Scope, meals};
use dispatch_driver_match::{
    DriverMatchStore, EvidenceKind, GivenRole, IdLink, Overview, Person, PersonEventKind,
    PersonRole, PersonTitle, Question, Strength,
};
use dispatch_driver_profiles::DriverProfilesStore;
use dispatch_paycom::fixtures;
use dispatch_timecard::TimecardStore;
use jiff::ToSpan;
use serde_json::{Value, json};

/// A day inside the fixture's pay period, so its timecards exist whatever today is.
const DAY: jiff::civil::Date = jiff::civil::date(2026, 9, 12);

/// A DSP whose Paycom roster and Amazon meal breaks name the same people in different
/// ways: a short form, a two-part surname, an exact match, a driver Paycom lacks and an
/// office employee.
fn ready() -> (tempfile::TempDir, Store, String, Context) {
    let (root, db, id) = common::bootstrapped();
    db.enable_all_features(&id).unwrap();
    let mut roster = fixtures::fixture_date("UTC", Some(DAY)).unwrap();
    for (code, name) in [
        ("E002", "REYES, ANTONIO"),
        ("E003", "HERNANDEZ ORTIZ, LUIS"),
        ("E005", "OKAFOR, SHANICE"),
    ] {
        let employee = roster["employees"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|e| e["code"] == code)
            .unwrap();
        employee["name"] = json!(name);
    }
    db.publish_timecards(&id, &roster).unwrap();
    let scope = Scope {
        date: s(&roster, "from").to_owned(),
        station: "DEMO1".into(),
        service_area_id: "area-demo".into(),
        provider: "provider-demo".into(),
        timezone: "UTC".into(),
    };
    let mut capture = meals::fixture(&scope);
    let base = capture.itineraries.remove(0);
    for (transporter, name) in [
        ("TREYES", "Tony Reyes"),
        ("TLUIS", "Luis Hernandez"),
        ("TTAYLOR", "Taylor Brooks"),
        ("TSHAY", "Shay Okafor"),
        ("TDMITRI", "Dmitri Volkov"),
    ] {
        let mut itinerary = base.clone();
        itinerary.id = format!("itinerary-{transporter}");
        itinerary.transporter_id = transporter.into();
        itinerary.driver = name.into();
        capture.itineraries.push(itinerary);
    }
    db.publish_meals(&id, "job-meals", &capture, &scope)
        .unwrap();
    let context = context(&db, &id);
    (root, db, id, context)
}

fn context(db: &Store, id: &str) -> Context {
    let owner = db
        .platform
        .one("SELECT id FROM users LIMIT 1", [])
        .unwrap()
        .unwrap();
    let auth = Auth {
        account: Account {
            user: serde_json::from_value(json!({
                "id":owner["id"],"email":"","firstName":"","lastName":"","platformOwner":true
            }))
            .unwrap(),
            scope: None,
            site: dispatch_core::foundation::config::Site::Admin,
        },
        hash: String::new(),
        csrf: String::new(),
        raw: String::new(),
        preview: None,
    };
    db.context(&auth, id, "driver_match.manage").unwrap()
}

/// The code holding an ID, in a Driver Match answer.
fn code(result: &Overview, source: Source, id: &str) -> String {
    result
        .people
        .iter()
        .find(|d| d.ids.iter().any(|i| i.source == source && i.id == id))
        .map(|d| d.code.clone())
        .unwrap_or_else(|| panic!("{id} has no person"))
}
fn person<'a>(result: &'a Overview, code: &str) -> &'a Person {
    result.people.iter().find(|d| d.code == code).unwrap()
}
/// The sources whose IDs a person holds, in their order.
fn known_to(result: &Overview, code: &str) -> Vec<&'static str> {
    person(result, code)
        .ids
        .iter()
        .map(|i| i.source.as_str())
        .collect()
}
/// How the ID `id` of `source` came to its person.
fn link(result: &Overview, source: Source, id: &str) -> IdLink {
    let holder = code(result, source, id);
    person(result, &holder)
        .ids
        .iter()
        .find(|i| i.source == source && i.id == id)
        .unwrap()
        .linked_by
}
/// The pairs the tab asks about, each as (person, candidate, strength, reasons).
fn pairs(result: &Overview) -> Vec<(&str, &str, Strength, Vec<EvidenceKind>)> {
    result
        .questions
        .iter()
        .filter_map(|q| match q {
            Question::Pair {
                person,
                candidate,
                strength,
                evidence,
            } => Some((
                person.as_str(),
                candidate.as_str(),
                *strength,
                evidence.iter().map(|e| e.kind).collect(),
            )),
            Question::Variant { .. } => None,
        })
        .collect()
}
/// How many IDs a name written another way joined, which wait to be confirmed.
fn variants(result: &Overview) -> usize {
    result
        .questions
        .iter()
        .filter(|q| matches!(q, Question::Variant { .. }))
        .count()
}
/// Whether a question asks about `code`.
fn asked(result: &Overview, code: &str) -> bool {
    result.questions.iter().any(|q| match q {
        Question::Pair {
            person, candidate, ..
        } => person == code || candidate == code,
        Question::Variant { person, .. } => person == code,
    })
}
/// How many people have the role `role`.
fn with_role(result: &Overview, role: PersonRole) -> usize {
    result.people.iter().filter(|d| d.role == role).count()
}
/// The subject the platform's activity log shows for the newest event of `action`.
fn shown(db: &Store, action: &str) -> String {
    db.audit_page(&dispatch_core::db::AuditQuery::default())
        .unwrap()
        .events
        .into_iter()
        .find(|e| e.action == action)
        .and_then(|e| e.target)
        .unwrap_or_else(|| panic!("no {action}"))
}
const PAYCOM: Source = dispatch_paycom::SOURCE;
const AMAZON: Source = dispatch_cortex::SOURCE;

#[test]
fn every_id_gets_one_code_and_only_certain_names_join_on_their_own() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    // Twelve employees and five drivers.
    assert_eq!(pass(&db, &id).unwrap(), 17);
    let result = db.driver_match(&id).unwrap();
    assert_eq!(result.people.len(), 15);
    assert!(result.checked_at.is_some());
    assert!(result.people.iter().all(|d| d.code.len() == 6));
    // Every code is listed once on the platform.
    assert_eq!(
        db.platform
            .count("SELECT count(*) FROM driver_codes WHERE dsp_id=?", [&id])
            .unwrap(),
        15
    );
    assert_eq!(result.sources, [PAYCOM, AMAZON]);
    let taylor = code(&result, PAYCOM, "E004");
    assert_eq!(taylor, code(&result, AMAZON, "TTAYLOR"));
    assert_eq!(link(&result, AMAZON, "TTAYLOR"), IdLink::Name);
    let luis = code(&result, PAYCOM, "E003");
    assert_eq!(luis, code(&result, AMAZON, "TLUIS"));
    assert_eq!(link(&result, AMAZON, "TLUIS"), IdLink::Variant);
    assert_eq!(variants(&result), 1);
    // A short form is suggested, never joined by itself.
    let antonio = code(&result, PAYCOM, "E002");
    let tony = code(&result, AMAZON, "TREYES");
    assert_ne!(antonio, tony);
    assert!(asked(&result, &antonio));
    // Nobody is office staff until the DSP says which departments drive.
    let avery = code(&result, PAYCOM, "E001");
    assert_eq!(known_to(&result, &avery), ["paycom"]);
    assert_eq!(person(&result, &avery).role, PersonRole::Driver);
    let dmitri = code(&result, AMAZON, "TDMITRI");
    assert_eq!(known_to(&result, &dmitri), ["amazon"]);
    assert_eq!(pairs(&result).len(), 2);
    assert_eq!(with_role(&result, PersonRole::Office), 0);
    // Amazon's drivers merge into Paycom's employees, whose codes they keep.
    let reyes = pairs(&result)
        .into_iter()
        .find(|(_, candidate, ..)| *candidate == antonio)
        .unwrap();
    assert_eq!((reyes.0, reyes.2), (tony.as_str(), Strength::Strong));
    // The Timecard settings' driver departments set the rest apart as office staff.
    let drivers = (dispatch_timecard::FEATURE.settings.iter())
        .find(|section| section.id == "timecard.drivers")
        .unwrap();
    let drive = |departments: &[&str], revision| {
        let values = json!({"all_departments": false, "departments": departments});
        let actor = &context.auth.user.id;
        dispatch_core::settings::save(&db, &id, actor, drivers, &values, revision, false).unwrap();
    };
    drive(&["Delivery"], 0);
    let staffed = db.driver_match(&id).unwrap();
    assert_eq!(person(&staffed, &avery).role, PersonRole::Office);
    assert_eq!(with_role(&staffed, PersonRole::Office), 1);
    assert_eq!(
        with_role(&staffed, PersonRole::Driver),
        staffed.people.len() - 1
    );
    // Whoever the meal breaks show driving drives, whatever department Paycom has them in.
    drive(&[], 1);
    let undriven = db.driver_match(&id).unwrap();
    assert_eq!(person(&undriven, &luis).role, PersonRole::Driver);
    assert_eq!(person(&undriven, &avery).role, PersonRole::Office);
    // Nothing new the second time, and nobody's code changes.
    assert_eq!(pass(&db, &id).unwrap(), 0);
    let again = db.driver_match(&id).unwrap();
    assert_eq!(code(&again, PAYCOM, "E002"), antonio);
    assert_eq!(code(&again, AMAZON, "TLUIS"), luis);
}

#[test]
fn a_merge_makes_one_person_and_the_old_code_still_finds_them() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let (antonio, tony) = (
        code(&before, PAYCOM, "E002"),
        code(&before, AMAZON, "TREYES"),
    );
    db.merge_people(&context, &tony, &antonio).unwrap();
    let after = db.driver_match(&id).unwrap();
    assert_eq!(code(&after, AMAZON, "TREYES"), antonio);
    assert_eq!(link(&after, AMAZON, "TREYES"), IdLink::Person);
    assert_eq!(pairs(&after).len(), 1);
    assert_eq!(after.people.len(), before.people.len() - 1);
    let details = db.person_details(&id, &tony).unwrap();
    assert_eq!(details.person.code, antonio);
    // The directory finds them by either code, as the tab lists them, with every ID and the
    // way each source writes their name.
    let everyone = people::read(&db, &id).unwrap();
    let theirs = everyone.person(&tony).unwrap();
    assert_eq!(
        (theirs.code.as_str(), theirs.role),
        (antonio.as_str(), person(&after, &antonio).role)
    );
    assert_eq!(
        (theirs.ids_of(PAYCOM), theirs.ids_of(AMAZON)),
        (&["E002".to_owned()][..], &["TREYES".to_owned()][..])
    );
    assert_eq!(theirs.names, ["Antonio Reyes", "Tony Reyes"]);
    assert!(theirs.confirmed);
    assert_eq!(everyone.iter().count(), after.people.len());
    let merged = details
        .history
        .iter()
        .find(|e| e.kind == PersonEventKind::Merged)
        .unwrap();
    assert_eq!(merged.code.as_deref(), Some(tony.as_str()));
    assert_eq!(merged.actor.as_deref(), Some("Platform support"));
    // Fourteen days, as Paycom and Amazon each saw them.
    assert_eq!(details.dates.len(), 14);
    assert_eq!(
        details
            .days
            .iter()
            .map(|d| (d.source, d.worked.len()))
            .collect::<Vec<_>>(),
        [(PAYCOM, 14), (AMAZON, 14)]
    );
    // Merging what is already merged is refused, as the page is out of date.
    let stale = db.merge_people(&context, &tony, &antonio).unwrap_err();
    assert_eq!(stale.code, "person_changed");
    let merge = db
        .platform
        .one("SELECT * FROM audit WHERE action='driver_match.merged'", [])
        .unwrap()
        .unwrap();
    assert_eq!(s(&merge, "dsp_id"), id);
    assert_eq!(s(&merge, "detail"), format!("{tony} into {antonio}"));
    // The entry names codes: what a collection says about someone stays in its database.
    let data: serde_json::Value = serde_json::from_str(s(&merge, "data")).unwrap();
    assert_eq!(data["target"], format!("{tony} and {antonio}"));
    // The log reads who they are from the collections as it is shown.
    assert_eq!(shown(&db, "driver_match.merged"), "Antonio Reyes");
}

/// A person confirms what a match by a name or a contact only suggested; a link someone
/// already decided, or an ID's first, has nothing to confirm.
#[test]
fn only_a_match_by_a_name_or_a_contact_is_confirmed() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    pass(&db, &id).unwrap();
    let luis = code(&db.driver_match(&id).unwrap(), PAYCOM, "E003");
    let confirm = |source, external: &str| db.confirm_link(&context, &luis, source, external);
    assert_eq!(confirm(PAYCOM, "E003").unwrap_err().code, "person_changed");
    confirm(AMAZON, "TLUIS").unwrap();
    let after = db.driver_match(&id).unwrap();
    assert_eq!(link(&after, AMAZON, "TLUIS"), IdLink::Person);
    assert_eq!(confirm(AMAZON, "TLUIS").unwrap_err().code, "person_changed");
}

#[test]
fn people_split_or_kept_apart_are_not_suggested_again() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let (antonio, tony) = (
        code(&before, PAYCOM, "E002"),
        code(&before, AMAZON, "TREYES"),
    );
    db.merge_people(&context, &tony, &antonio).unwrap();
    // Only an ID someone holds comes off them.
    let theirs = db
        .split_off(&context, &antonio, AMAZON, "TLUIS")
        .unwrap_err();
    assert_eq!(theirs.code, "person_changed");
    db.split_off(&context, &antonio, AMAZON, "TREYES").unwrap();
    let split = db.driver_match(&id).unwrap();
    let fresh = code(&split, AMAZON, "TREYES");
    assert!(fresh != antonio && fresh != tony && fresh.len() == 6);
    assert!(!asked(&split, &antonio));
    let refused = db
        .split_off(&context, &fresh, AMAZON, "TREYES")
        .unwrap_err();
    assert_eq!(refused.code, "person_single_id");
    let (shanice, shay) = (code(&split, PAYCOM, "E005"), code(&split, AMAZON, "TSHAY"));
    db.keep_apart(&context, &shay, &shanice).unwrap();
    let apart = db.driver_match(&id).unwrap();
    assert!(pairs(&apart).is_empty());
    assert_eq!(known_to(&apart, &shanice), ["paycom"]);
    let kept_apart = |code: &str, other: &str| {
        db.person_details(&id, code)
            .unwrap()
            .history
            .iter()
            .any(|e| e.kind == PersonEventKind::Apart && e.code.as_deref() == Some(other))
    };
    assert!(kept_apart(&shay, &shanice));
    assert_eq!(shown(&db, "driver_match.split"), "Tony Reyes");
    assert_eq!(
        shown(&db, "driver_match.kept_apart"),
        "Shay Okafor and Shanice Okafor"
    );
    // Whoever Shay joins is kept apart from Shanice too.
    let dmitri = code(&apart, AMAZON, "TDMITRI");
    db.merge_people(&context, &shay, &dmitri).unwrap();
    assert!(kept_apart(&dmitri, &shanice));
}

#[test]
fn someone_only_amazon_saw_long_ago_has_left_and_is_not_asked_about() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    let old = Scope {
        date: (DAY - 40.days()).to_string(),
        station: "DEMO1".into(),
        service_area_id: "area-demo".into(),
        provider: "provider-demo".into(),
        timezone: "UTC".into(),
    };
    let mut capture = meals::fixture(&old);
    capture.itineraries.truncate(1);
    let gone = &mut capture.itineraries[0];
    gone.id = "itinerary-TGONE".into();
    gone.transporter_id = "TGONE".into();
    // Paycom's Jamie Collins shares the last name.
    gone.driver = "Morgan Collins".into();
    db.publish_meals(&id, "job-old-meals", &capture, &old)
        .unwrap();
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let gone = code(&result, AMAZON, "TGONE");
    assert_eq!(person(&result, &gone).role, PersonRole::Former);
    // Seen lately, Dmitri still waits for someone to find them in Paycom.
    let dmitri = code(&result, AMAZON, "TDMITRI");
    assert_eq!(person(&result, &dmitri).role, PersonRole::Driver);
    // Nobody asks whether someone who has left is someone else.
    assert!(!asked(&result, &gone));
    assert_eq!(pairs(&result).len(), 2);
    // Paycom's roster lists everyone else, so nobody else has left.
    assert_eq!(with_role(&result, PersonRole::Former), 1);
}

/// The links the meal-break page saved before Driver Match become its own decisions once,
/// and the page's setting goes.
#[test]
fn links_the_meal_break_page_saved_become_decisions() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    pass(&db, &id).unwrap();
    let antonio = code(&db.driver_match(&id).unwrap(), PAYCOM, "E002");
    // A link for a driver no collection has named yet, and one Driver Match already made.
    let dsp = db.dsp(&id).unwrap();
    dsp.set(
        "employees.provider_links",
        &json!({"revision": 4, "links": [
            {"id": "employee_1", "cortexId": "TGONE", "paycomCode": "E002"},
            {"id": "employee_2", "cortexId": "TREYES", "paycomCode": "E005"},
        ], "separate": null}),
    )
    .unwrap();
    dsp.exec(
        "UPDATE person_ids SET linked_by='saved' WHERE external_id='TREYES'",
        [],
    )
    .unwrap();
    dsp.exec(
        "DELETE FROM owner_migrations WHERE owner='driver_match' AND id=2",
        [],
    )
    .unwrap();
    drop(dsp);
    let config = db.config.clone();
    drop(db);
    let db = startup::prepare_storage(config).unwrap();
    let held: Vec<(String, String, String)> = db
        .dsp(&id)
        .unwrap()
        .query_as(
            "SELECT external_id,code,linked_by FROM person_ids \
             WHERE external_id IN ('TGONE','TREYES') ORDER BY external_id",
            [],
        )
        .unwrap();
    let tony = &held[1].1;
    assert_eq!(
        held,
        [
            ("TGONE".to_owned(), antonio.clone(), "person".to_owned()),
            ("TREYES".to_owned(), tony.clone(), "person".to_owned()),
        ]
    );
    let setting = db
        .dsp(&id)
        .unwrap()
        .setting("employees.provider_links", Value::Null)
        .unwrap();
    assert!(setting.is_null());
}

/// A roster of the DSP's company as Amazon lists it, each as (transporter ID, name, status,
/// roles), with an email address made of their name, published as the roster's collection
/// would.
fn roster(db: &Store, id: &str, listed: &[(&str, &str, &str, &str)]) {
    collected(
        db,
        id,
        "job-roster",
        listed.iter().map(|(transporter, name, status, roles)| {
            let email = format!("{}@example.com", name.to_lowercase().replace(' ', "."));
            json!({"transporter_id":transporter,"full_name":name,"email_address":email,
                "operational_status":status,"roles":roles})
        }),
    );
}
/// A roster of the DSP's company listing `associates`, each as Amazon writes one, published as
/// the roster's collection `job` would.
fn collected(db: &Store, id: &str, job: &str, associates: impl IntoIterator<Item = Value>) {
    db.set_profile(id, json!({"abbreviation":"TST"})).unwrap();
    let request = json!({"collection":"associates","dspAbbreviation":"TST"});
    let collected = dispatch_cortex::COLLECTOR.fixture("UTC", &request).unwrap();
    let mut capture: associates::Capture = serde_json::from_value(collected.data).unwrap();
    capture.photos.clear();
    capture.associates = associates
        .into_iter()
        .map(|associate| associates::Associate::read(associate).unwrap().unwrap())
        .collect();
    db.publish_roster(id, job, &capture).unwrap();
}

/// A person is shown by the first source's name in the sources' order, and an ID by the first
/// spelling in the kinds' order: Amazon's roster before its meal breaks, Paycom before Amazon.
#[test]
fn the_first_source_and_kind_in_order_name_a_person() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    roster(&db, &id, &[("TREYES", "Anthony Reyes", "ACTIVE", "Driver")]);
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let tony = code(&before, AMAZON, "TREYES");
    assert_eq!(person(&before, &tony).name, "Anthony Reyes");
    let antonio = code(&before, PAYCOM, "E002");
    db.merge_people(&context, &tony, &antonio).unwrap();
    let after = db.driver_match(&id).unwrap();
    assert_eq!(person(&after, &antonio).name, "Antonio Reyes");
}

/// Someone hired again keeps the name their current ID has, in the activity log as on the page,
/// though their offboarded ID was linked first.
#[test]
fn the_activity_log_names_a_returning_driver_as_the_page_does() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    roster(
        &db,
        &id,
        &[
            ("TPAT0", "Patricia Quinn", "OFFBOARDED", "Driver"),
            ("TPAT", "Pat Quinn", "ACTIVE", "Driver"),
        ],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let (former, active) = (
        code(&result, AMAZON, "TPAT0"),
        code(&result, AMAZON, "TPAT"),
    );
    db.merge_people(&context, &active, &former).unwrap();
    let merged = db.driver_match(&id).unwrap();
    assert_eq!(person(&merged, &former).name, "Pat Quinn");
    assert_eq!(shown(&db, "driver_match.merged"), "Pat Quinn");
}

#[test]
fn the_roster_says_who_drives_who_helps_and_who_has_left() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    roster(
        &db,
        &id,
        &[
            ("TCASEY", "Casey Rivera", "ACTIVE", "Helper"),
            ("TDANA", "Dana Whitfield", "ACTIVE", "Driver, Helper"),
            ("TPAT", "Pat Quinn", "INACTIVE", "Driver"),
            ("TDREW", "Drew Sullivan", "OFFBOARDED", "Driver"),
            ("TDMITRI", "Dmitri Volkov", "OFFBOARDED", "Driver"),
            ("TROBIN", "Robin Chen", "ACTIVE", "Driver"),
            ("TROBIN0", "Robin Chen", "OFFBOARDED", "Driver"),
        ],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    // The roster's name joins Paycom's employee, and says they help.
    let casey = code(&result, PAYCOM, "E006");
    assert_eq!(casey, code(&result, AMAZON, "TCASEY"));
    assert_eq!(person(&result, &casey).role, PersonRole::Helper);
    // Listed as active, Dana works for the DSP though nothing shows them on a route yet.
    let dana = code(&result, AMAZON, "TDANA");
    assert_eq!(person(&result, &dana).role, PersonRole::Driver);
    // Inactive, unseen and on no other roster, Pat has left.
    let pat = code(&result, AMAZON, "TPAT");
    assert_eq!(person(&result, &pat).role, PersonRole::Former);
    // Offboarded, Drew has left though payroll lists them still, and Dmitri though a meal break
    // saw them lately; neither is asked about.
    let drew = code(&result, PAYCOM, "E010");
    assert_eq!(drew, code(&result, AMAZON, "TDREW"));
    let dmitri = code(&result, AMAZON, "TDMITRI");
    for gone in [&drew, &dmitri] {
        assert_eq!(person(&result, gone).role, PersonRole::Offboarded);
        assert!(!asked(&result, gone));
    }
    // Robin, offboarded and hired again under a new ID, is back once someone says they're one.
    let (robin, before) = (
        code(&result, AMAZON, "TROBIN"),
        code(&result, AMAZON, "TROBIN0"),
    );
    assert_eq!(person(&result, &before).role, PersonRole::Offboarded);
    db.merge_people(&context, &before, &robin).unwrap();
    let merged = db.driver_match(&id).unwrap();
    let robin = code(&merged, AMAZON, "TROBIN0");
    assert_eq!(person(&merged, &robin).role, PersonRole::Driver);
}

/// A role someone gives says what no source can: someone the roster lists as a driver is
/// management once given a title, to every feature, until it's taken away, offboarded too; a
/// helper given Driver drives, and a driver given Helper only helps; someone given Offboarded is,
/// however lately anything saw them; someone who has left is still former; and a merge carries
/// it to whoever keeps the IDs.
#[test]
fn a_role_given_holds_whatever_their_sources_show() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    roster(
        &db,
        &id,
        &[
            ("TDANA", "Dana Whitfield", "ACTIVE", "Driver, Helper"),
            ("TPAT", "Pat Quinn", "INACTIVE", "Driver"),
            ("TDMITRI", "Dmitri Volkov", "OFFBOARDED", "Driver"),
            ("TCASEY", "Casey Lindqvist", "ACTIVE", "Helper"),
            ("TSHAY", "Shay Okafor", "ACTIVE", "Driver"),
        ],
    );
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let (dana, pat, dmitri, casey, shay) = (
        code(&before, AMAZON, "TDANA"),
        code(&before, AMAZON, "TPAT"),
        code(&before, AMAZON, "TDMITRI"),
        code(&before, AMAZON, "TCASEY"),
        code(&before, AMAZON, "TSHAY"),
    );
    let (antonio, tony) = (
        code(&before, PAYCOM, "E002"),
        code(&before, AMAZON, "TREYES"),
    );
    let title = |title| Some(GivenRole::Title(title));
    db.give_role(&context, &dana, title(PersonTitle::Dispatch))
        .unwrap();
    db.give_role(&context, &pat, title(PersonTitle::Owner))
        .unwrap();
    // A dispatcher whose DA account Amazon offboarded still works in the office.
    db.give_role(&context, &dmitri, title(PersonTitle::Dispatch))
        .unwrap();
    db.give_role(&context, &casey, Some(GivenRole::Driver))
        .unwrap();
    // On the roster as active, with a meal break lately, Shay is gone all the same.
    db.give_role(&context, &shay, Some(GivenRole::Offboarded))
        .unwrap();
    let titled = db.driver_match(&id).unwrap();
    let role = |result: &Overview, code: &str| {
        let person = person(result, code);
        (person.role, person.title)
    };
    assert_eq!(
        role(&titled, &dana),
        (PersonRole::Office, Some(PersonTitle::Dispatch))
    );
    assert_eq!(role(&titled, &pat), (PersonRole::Former, None));
    assert_eq!(
        role(&titled, &dmitri),
        (PersonRole::Office, Some(PersonTitle::Dispatch))
    );
    assert_eq!(role(&titled, &casey), (PersonRole::Driver, None));
    assert_eq!(role(&titled, &shay), (PersonRole::Offboarded, None));
    assert_eq!(person(&titled, &shay).given, Some(GivenRole::Offboarded));
    let everyone = people::read(&db, &id).unwrap();
    let theirs = everyone.person(&dana).unwrap();
    assert_eq!(
        (theirs.role, theirs.title),
        (PersonRole::Office, Some(PersonTitle::Dispatch))
    );
    let entry = db
        .platform
        .one(
            "SELECT * FROM audit WHERE action='driver_match.role_given' AND detail=?",
            [&dana],
        )
        .unwrap()
        .unwrap();
    let data: Value = serde_json::from_str(s(&entry, "data")).unwrap();
    assert_eq!(
        data["changes"],
        json!([{"field":"role","from":null,"to":"Dispatch"}])
    );
    db.give_role(&context, &dana, Some(GivenRole::Helper))
        .unwrap();
    let helping = db.driver_match(&id).unwrap();
    assert_eq!(role(&helping, &dana), (PersonRole::Helper, None));
    db.give_role(&context, &dana, None).unwrap();
    let cleared = db.driver_match(&id).unwrap();
    assert_eq!(role(&cleared, &dana), (PersonRole::Driver, None));
    // The person kept takes the role of the one merged into them, unless they have their own.
    db.give_role(&context, &tony, title(PersonTitle::FleetManager))
        .unwrap();
    db.merge_people(&context, &tony, &antonio).unwrap();
    let merged = db.driver_match(&id).unwrap();
    assert_eq!(
        role(&merged, &antonio),
        (PersonRole::Office, Some(PersonTitle::FleetManager))
    );
    let entry = db
        .platform
        .one(
            "SELECT * FROM audit WHERE action='driver_match.merged' AND detail=?",
            [format!("{tony} into {antonio}")],
        )
        .unwrap()
        .unwrap();
    let data: Value = serde_json::from_str(s(&entry, "data")).unwrap();
    assert_eq!(
        data["changes"][1],
        json!({"field":"role","from":null,"to":"Fleet Manager"})
    );
    db.give_role(&context, &dana, title(PersonTitle::Dispatch))
        .unwrap();
    db.merge_people(&context, &dana, &antonio).unwrap();
    let kept = db.driver_match(&id).unwrap();
    assert_eq!(
        role(&kept, &antonio),
        (PersonRole::Office, Some(PersonTitle::FleetManager))
    );
    // A role for a code merged into another was chosen on a page since out of date.
    let stale = db
        .give_role(&context, &tony, title(PersonTitle::Manager))
        .unwrap_err();
    assert_eq!(stale.code, "person_changed");
}

/// A number someone added to a person is theirs wherever the directory is asked, however it's
/// written, and goes with them when they're merged into someone; nobody else can have it while
/// they do, and once it's taken off them again it's no one's.
#[test]
fn a_number_added_is_the_persons_and_follows_them_into_a_merge() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let (antonio, tony) = (
        code(&before, PAYCOM, "E002"),
        code(&before, AMAZON, "TREYES"),
    );
    let holder = |number: &str| -> Vec<String> {
        let everyone = people::read(&db, &id).unwrap();
        let held = everyone.by_phone(number);
        held.iter().map(|person| person.code.clone()).collect()
    };

    people::add_phone(&db, &context, &tony, "+12065550188").unwrap();
    assert_eq!(holder("(206) 555-0188"), [tony.as_str()]);
    let everyone = people::read(&db, &id).unwrap();
    let theirs = everyone.person(&tony).unwrap();
    assert_eq!(theirs.added_phones, ["+12065550188"]);
    assert!(theirs.phones.contains(&"+12065550188".to_owned()));
    let taken = people::add_phone(&db, &context, &antonio, "2065550188").unwrap_err();
    assert_eq!(taken.code, "driver_match_phone_taken");
    let entry = db
        .platform
        .one(
            "SELECT * FROM audit WHERE action='driver_match.phone_added' AND detail=?",
            [&tony],
        )
        .unwrap()
        .unwrap();
    let data: Value = serde_json::from_str(s(&entry, "data")).unwrap();
    assert_eq!(
        data["changes"],
        json!([{"field":"phone","from":null,"to":"+12065550188"}])
    );

    db.merge_people(&context, &tony, &antonio).unwrap();
    assert_eq!(holder("2065550188"), [antonio.as_str()]);
    assert_eq!(
        db.person_details(&id, &antonio).unwrap().added_phones,
        ["+12065550188"]
    );

    // Taken off someone it isn't theirs, as a sheet read before it moved does, it stays.
    let taylor = code(&before, AMAZON, "TTAYLOR");
    let stale = people::remove_phone(&db, &context, &taylor, "2065550188").unwrap_err();
    assert_eq!(stale.code, "person_changed");
    assert_eq!(holder("2065550188"), [antonio.as_str()]);
    // Their code before the merge still names them.
    people::remove_phone(&db, &context, &tony, "206-555-0188").unwrap();
    assert!(holder("2065550188").is_empty());
    let again = people::remove_phone(&db, &context, &antonio, "2065550188").unwrap_err();
    assert_eq!(again.code, "not_found");
}

/// A number added to a driver is their default, the first of theirs, the latest added first,
/// ahead of the personal phone Amazon's roster has, which stays theirs; a collection bringing
/// them another never changes or removes it, and once it's taken off them, the number added
/// before it is their default again.
#[test]
fn a_number_added_is_the_drivers_default_whatever_a_collection_brings() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    let listing = |job: &str, phone: &str| {
        collected(
            &db,
            &id,
            job,
            [json!({"transporter_id":"TREYES","full_name":"Tony Reyes",
                "operational_status":"ACTIVE","roles":"Driver","personal_phone_number":phone})],
        );
        pass(&db, &id).unwrap();
    };
    listing("job-roster-1", "+12065550100");
    let tony = code(&db.driver_match(&id).unwrap(), AMAZON, "TREYES");
    let theirs = || {
        let person = people::read(&db, &id)
            .unwrap()
            .person(&tony)
            .unwrap()
            .clone();
        (person.phones, person.added_phones)
    };
    assert_eq!(theirs().0, ["+12065550100"]);

    people::add_phone(&db, &context, &tony, "+12065550188").unwrap();
    people::add_phone(&db, &context, &tony, "+12065550199").unwrap();
    let added = ["+12065550199", "+12065550188"];
    let (phones, added_phones) = theirs();
    assert_eq!(phones, [added[0], added[1], "+12065550100"]);
    assert_eq!(added_phones, added);
    assert_eq!(db.person_details(&id, &tony).unwrap().added_phones, added);

    listing("job-roster-2", "+12065550111");
    let (phones, added_phones) = theirs();
    assert_eq!(phones, [added[0], added[1], "+12065550111"]);
    assert_eq!(added_phones, added);

    people::remove_phone(&db, &context, &tony, added[0]).unwrap();
    assert_eq!(theirs().0, [added[1], "+12065550111"]);
}

#[test]
fn a_feature_switched_off_says_nothing_and_its_ids_wait_for_it() {
    dispatch_backend::install();
    let (_root, db, id, context) = ready();
    pass(&db, &id).unwrap();
    let before = db.driver_match(&id).unwrap();
    let taylor = code(&before, PAYCOM, "E004");
    db.set_feature(&id, "timecard", false, &context.auth.user.id)
        .unwrap();
    // Without Timecard, Paycom names nobody: Taylor is Amazon's driver alone, and nothing
    // new is matched.
    assert_eq!(pass(&db, &id).unwrap(), 0);
    let off = db.driver_match(&id).unwrap();
    assert_eq!(off.sources, [AMAZON]);
    assert_eq!(known_to(&off, &taylor), ["amazon"]);
    assert!(pairs(&off).is_empty());
    // Back on, every link is as it was, with nothing to decide again.
    db.set_feature(&id, "timecard", true, &context.auth.user.id)
        .unwrap();
    let on = db.driver_match(&id).unwrap();
    assert_eq!(code(&on, PAYCOM, "E004"), taylor);
    assert_eq!(known_to(&on, &taylor), ["paycom", "amazon"]);
    assert_eq!(pairs(&on).len(), pairs(&before).len());
}

/// The DSP's Slack workspace `team`, its members each as (member ID, name, email address,
/// whether their account is active), as reading them keeps them.
#[cfg(feature = "slack")]
fn slack(db: &Store, team: &str, id: &str, members: &[(&str, &str, Option<&str>, bool)]) {
    let dsp = db.dsp(id).unwrap();
    dsp.exec(
        "INSERT INTO slack_workspaces(team_id,name,status,scopes,bot_user_id,app_id,connected_at) \
         VALUES (?,'Operations','connected','users:read users:read.email','U0BOT','A0APP',?)",
        [team, "2026-01-01T00:00:00Z"],
    )
    .unwrap();
    for (user, name, email, active) in members {
        dsp.exec(
            "INSERT INTO slack_members(team_id,user_id,name,email,active,guest) \
             VALUES (?,?,?,?,?,0)",
            rusqlite::params![team, user, name, email, active],
        )
        .unwrap();
    }
}

/// Disconnects the DSP's Slack workspace `team`, forgetting its members as disconnecting does.
#[cfg(feature = "slack")]
fn disconnect(db: &Store, id: &str, team: &str) {
    let dsp = db.dsp(id).unwrap();
    for table in ["slack_members", "slack_workspaces"] {
        dsp.exec(&format!("DELETE FROM {table} WHERE team_id=?"), [team])
            .unwrap();
    }
}

#[cfg(feature = "slack")]
#[test]
fn slack_members_join_by_email_and_whom_only_slack_knows_works_in_the_office() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    roster(
        &db,
        &id,
        &[
            ("TJORDAN", "Jordan Ellis", "ACTIVE", "Driver"),
            ("TPAT", "Pat Quinn", "INACTIVE", "Driver"),
        ],
    );
    // Slack is none of the DSP's systems until it names someone: no card says "Not in Slack"
    // while a workspace waits for its admin to let Dispatch read its members.
    let slack_ids = Source::parse("slack").unwrap();
    assert!(!db.driver_match(&id).unwrap().sources.contains(&slack_ids));
    slack(
        &db,
        "T0OPS",
        &id,
        &[
            (
                "U0JORDAN",
                "Jordan R Ellis",
                Some("Jordan.Ellis@example.com"),
                true,
            ),
            (
                "U0MORGAN",
                "Morgan Lane",
                Some("morgan.lane@example.com"),
                true,
            ),
            ("U0JESSE", "Jesse Kline", None, false),
            ("U0PAT", "Pat Quinn", Some("pat.quinn@example.com"), true),
        ],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let slack = slack_ids;
    assert!(result.sources.contains(&slack));
    // The roster's email address joins the member to the driver.
    let jordan = code(&result, AMAZON, "TJORDAN");
    assert_eq!(code(&result, slack, "T0OPS:U0JORDAN"), jordan);
    assert_eq!(person(&result, &jordan).role, PersonRole::Driver);
    let member = person(&result, &jordan)
        .ids
        .iter()
        .find(|i| i.source == slack)
        .unwrap();
    assert_eq!(member.linked_by, IdLink::Email);
    // Someone only Slack knows works in the office while their account is active.
    let morgan = code(&result, slack, "T0OPS:U0MORGAN");
    assert_eq!(known_to(&result, &morgan), ["slack"]);
    assert_eq!(person(&result, &morgan).role, PersonRole::Office);
    let jesse = code(&result, slack, "T0OPS:U0JESSE");
    assert_eq!(person(&result, &jesse).role, PersonRole::Former);
    // Slack keeps nobody working: Pat left Amazon's roster, whatever Slack says.
    let pat = code(&result, AMAZON, "TPAT");
    assert_eq!(code(&result, slack, "T0OPS:U0PAT"), pat);
    assert_eq!(person(&result, &pat).role, PersonRole::Former);
}

/// Someone in two of the DSP's workspaces is one person, holding each workspace's member ID,
/// whichever workspace was connected first and however the workspaces come and go.
#[cfg(feature = "slack")]
#[test]
fn a_member_of_two_workspaces_is_one_person_however_the_workspaces_come_and_go() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    roster(&db, &id, &[("TJORDAN", "Jordan Ellis", "ACTIVE", "Driver")]);
    let members = Source::parse("slack").unwrap();
    let operations: &[(&str, &str, Option<&str>, bool)] = &[
        (
            "U0JORDAN",
            "Jordan Ellis",
            Some("jordan.ellis@example.com"),
            true,
        ),
        ("U0LUIS", "Luis Hernandez", Some("luis@example.com"), true),
    ];
    slack(&db, "T0OPS", &id, operations);
    // Their accounts in the other workspace share their email addresses, so neither
    // address nor name is theirs alone among Slack's IDs, but both are among its people.
    slack(
        &db,
        "T0YARD",
        &id,
        &[
            (
                "U0JE",
                "Jordan Ellis",
                Some("Jordan.Ellis@example.com"),
                true,
            ),
            ("U0LH", "Luis Hernandez", Some("luis@example.com"), true),
        ],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let jordan = code(&result, AMAZON, "TJORDAN");
    let luis = code(&result, AMAZON, "TLUIS");
    let accounts = |result: &Overview| {
        [
            ["T0OPS:U0JORDAN", "T0YARD:U0JE"].map(|member| code(result, members, member)),
            ["T0OPS:U0LUIS", "T0YARD:U0LH"].map(|member| code(result, members, member)),
        ]
    };
    let together = [
        [jordan.clone(), jordan.clone()],
        [luis.clone(), luis.clone()],
    ];
    assert_eq!(accounts(&result), together);
    let links: Vec<IdLink> = person(&result, &jordan)
        .ids
        .iter()
        .filter(|i| i.source == members)
        .map(|i| i.linked_by)
        .collect();
    assert_eq!(links, [IdLink::Email, IdLink::Account]);

    // A workspace disconnected leaves its accounts idle, and connected again brings them back
    // to the same people.
    disconnect(&db, &id, "T0OPS");
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let yard = ["T0YARD:U0JE", "T0YARD:U0LH"].map(|member| code(&result, members, member));
    assert_eq!(yard, [jordan.clone(), luis.clone()]);
    assert!(
        person(&result, &jordan)
            .ids
            .iter()
            .all(|i| i.id != "T0OPS:U0JORDAN")
    );
    slack(&db, "T0OPS", &id, operations);
    pass(&db, &id).unwrap();
    assert_eq!(accounts(&db.driver_match(&id).unwrap()), together);

    // With every workspace gone, Slack is none of the DSP's systems; a workspace connected in
    // their place, with new accounts for the same people, joins them, by an email address or
    // by a name nobody else carries.
    disconnect(&db, &id, "T0OPS");
    disconnect(&db, &id, "T0YARD");
    pass(&db, &id).unwrap();
    assert!(!db.driver_match(&id).unwrap().sources.contains(&members));
    slack(
        &db,
        "T0NEW",
        &id,
        &[
            (
                "U0J",
                "Jordan Ellis",
                Some("jordan.ellis@example.com"),
                true,
            ),
            ("U0L", "Luis Hernandez", Some("luis.h@example.com"), true),
        ],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let new = ["T0NEW:U0J", "T0NEW:U0L"].map(|member| code(&result, members, member));
    assert_eq!(new, [jordan, luis]);
}

/// Someone with an account in each of two workspaces, under different email addresses, gets a
/// person for the second, and Driver Match asks whether the two are one: Slack knowing both
/// says nothing, as one person may have several accounts.
#[cfg(feature = "slack")]
#[test]
fn an_account_under_another_address_is_asked_about() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    roster(&db, &id, &[("TJORDAN", "Jordan Ellis", "ACTIVE", "Driver")]);
    slack(
        &db,
        "T0OPS",
        &id,
        &[(
            "U0JORDAN",
            "Jordan Ellis",
            Some("jordan.ellis@example.com"),
            true,
        )],
    );
    slack(
        &db,
        "T0YARD",
        &id,
        &[("U0JE", "Jordan Ellis", Some("jordan.e@example.com"), true)],
    );
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let jordan = code(&result, AMAZON, "TJORDAN");
    let other = code(&result, Source::parse("slack").unwrap(), "T0YARD:U0JE");
    assert_ne!(other, jordan);
    assert!(
        pairs(&result)
            .iter()
            .any(|(person, candidate, ..)| (*person, *candidate)
                == (other.as_str(), jordan.as_str()))
    );
}

/// A phone number that isn't North American matches nobody, and is still shown.
#[cfg(feature = "slack")]
#[test]
fn a_phone_number_nobody_is_matched_by_is_still_shown() {
    dispatch_backend::install();
    let (_root, db, id, _) = ready();
    slack(
        &db,
        "T0OPS",
        &id,
        &[(
            "U0MORGAN",
            "Morgan Lane",
            Some("morgan.lane@example.com"),
            true,
        )],
    );
    db.dsp(&id)
        .unwrap()
        .exec("UPDATE slack_members SET phone='+44 20 7946 0958'", [])
        .unwrap();
    pass(&db, &id).unwrap();
    let result = db.driver_match(&id).unwrap();
    let members = Source::parse("slack").unwrap();
    let morgan = code(&result, members, "T0OPS:U0MORGAN");
    let shown: Vec<&str> = person(&result, &morgan)
        .ids
        .iter()
        .flat_map(|i| i.phones.iter().map(String::as_str))
        .collect();
    assert_eq!(shown, ["+44 20 7946 0958"]);
}
