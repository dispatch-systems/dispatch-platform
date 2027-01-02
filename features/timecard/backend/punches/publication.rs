use dispatch_core::{
    Result,
    db::{Store, flag, s},
    foundation::crypto,
};
use dispatch_paycom::{
    self as paycom,
    timecards::{contacts, sources, validate_workforce},
};
use rusqlite::params;
use serde_json::{Value, json};
pub(crate) fn publish_timecards(store: &Store, id: &str, value: &Value) -> Result<Value> {
    validate_workforce(value)?;
    let db = store.collector(id, paycom::PROVIDER)?;
    let mut employees = value["employees"].as_array().unwrap().clone();
    employees.sort_by(|a, b| s(a, "code").cmp(s(b, "code")));
    let mut timecards = value["timecards"].as_array().unwrap().clone();
    timecards.sort_by(|a, b| {
        (s(a, "employeeCode"), s(a, "date")).cmp(&(s(b, "employeeCode"), s(b, "date")))
    });
    // Links are part of the fingerprint so a collection whose hours did not
    // change still publishes them; payloads without links keep their digest.
    let mut sources = sources(value).to_vec();
    sources.sort_by(|a, b| s(a, "employeeCode").cmp(s(b, "employeeCode")));
    let mut fingerprint =
        json!({"from":value["from"],"to":value["to"],"employees":employees,"timecards":timecards});
    if !sources.is_empty() {
        fingerprint["sources"] = json!(sources);
    }
    let fingerprint = crypto::sha(serde_json::to_vec(&fingerprint)?);
    db.transaction(|| {
        super::people_summary::prepare(&db)?;
        // Kept as last read, beside the publications: a collection that didn't read someone's
        // record brings no contact of theirs, and one that changed nothing else still does.
        for contact in contacts(value) {
            db.exec(
                "INSERT INTO paycom_contacts(code,phone,email,collected_at) VALUES (?,?,?,?) \
                 ON CONFLICT(code) DO UPDATE SET phone=excluded.phone,email=excluded.email,\
                 collected_at=excluded.collected_at WHERE excluded.collected_at>=collected_at",
                [
                    s(contact, "employeeCode"),
                    s(contact, "phone"),
                    s(contact, "email"),
                    s(value, "collectedAt"),
                ],
            )?;
        }
        let previous = db.setting("paycom.publicationFingerprint", Value::Null)?;
        if s(&previous, "digest") == fingerprint {
            let updated = db.exec(
                "UPDATE publications SET collected_at=? WHERE id=? AND \
                active=1 AND collected_at<=?",
                [
                    s(value, "collectedAt"),
                    s(&previous, "id"),
                    s(value, "collectedAt"),
                ],
            )?;
            if updated == 1 {
                super::people_summary::published(&db, s(&previous, "id"))?;
                return Ok(());
            }
        }
        let publication = crypto::id("pub")?;
        db.exec(
            "INSERT INTO publications(id,collected_at,period_from,period_to) VALUES (?,?,?,?)",
            [
                &publication,
                s(value, "collectedAt"),
                s(value, "from"),
                s(value, "to"),
            ],
        )?;
        for e in value["employees"].as_array().unwrap() {
            db.exec(
                "INSERT INTO employees VALUES (?,?,?,?,?,?,?)",
                params![
                    publication,
                    s(e, "code"),
                    s(e, "name"),
                    s(e, "department"),
                    s(e, "position"),
                    s(e, "station"),
                    flag(e, "active")
                ],
            )?;
        }
        for t in value["timecards"].as_array().unwrap() {
            db.exec(
                "INSERT INTO timecards VALUES (?,?,?,?,?,?)",
                params![
                    publication,
                    s(t, "employeeCode"),
                    s(t, "date"),
                    t["hours"].as_f64(),
                    s(t, "status"),
                    t["punches"].to_string()
                ],
            )?;
            if let Some(rows) = t.get("payRows") {
                db.exec(
                    "INSERT INTO timecard_pay_rows VALUES (?,?,?,?)",
                    params![
                        publication,
                        s(t, "employeeCode"),
                        s(t, "date"),
                        rows.to_string()
                    ],
                )?;
            }
        }
        for source in &sources {
            db.exec(
                "INSERT INTO timecard_sources VALUES (?,?,?,?)",
                params![
                    publication,
                    s(source, "employeeCode"),
                    s(source, "periodKey"),
                    s(source, "url")
                ],
            )?;
        }
        // Refreshing an older period must not replace the current employee roster.
        let newest: (String,) = db
            .one_as(
                "SELECT id FROM publications ORDER BY \
            period_to DESC,period_from DESC,collected_at DESC,rowid DESC LIMIT 1",
                [],
            )?
            .unwrap();
        db.exec(
            "UPDATE publications SET active=0 WHERE active=1 AND id<>?",
            [&newest.0],
        )?;
        db.exec("UPDATE publications SET active=1 WHERE id=?", [&newest.0])?;
        if newest.0 == publication {
            db.set(
                "paycom.publicationFingerprint",
                &json!({"id":publication,"digest":fingerprint}),
            )?;
        }
        super::people_summary::published(&db, &publication)?;
        Ok(())
    })?;
    Ok(
        json!({"employees":value["employees"].as_array().unwrap().len(),
            "timecards":value["timecards"].as_array().unwrap().len(),"collectedAt":value["collectedAt"]}),
    )
}
