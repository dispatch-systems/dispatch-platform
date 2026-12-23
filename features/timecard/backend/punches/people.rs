//! Paycom's employees, as Driver Match reads them: each as the newest roster lists them,
//! seen on the days they worked.
use dispatch_core::{
    Result,
    db::{Db, Store, n, s},
    manifest::people::{self, KindInfo, Named, People, Workdays},
};
use dispatch_paycom as paycom;
use std::collections::{BTreeMap, BTreeSet};

/// Every employee Paycom has listed, counted in the days they worked. Its settings say which
/// departments drive.
pub const PEOPLE: People = People::new(
    KindInfo {
        id: "timecards",
        order: 10,
        label: "Timecards",
        icon: "CalendarDays",
    },
    paycom::SOURCE,
    employees,
)
.records("day", |store, dsp| {
    let db = store.collector(dsp, paycom::PROVIDER)?;
    let sql = if super::people_summary::valid(&db)? {
        "SELECT employee_code id,count(*) count,max(date) last \
         FROM paycom_people_workdays GROUP BY employee_code"
    } else {
        "SELECT employee_code id,count(DISTINCT date) count,max(date) last \
         FROM timecards WHERE hours>0 GROUP BY employee_code"
    };
    people::records(&db, sql)
})
.workdays(workdays)
.driver_departments(driver_departments)
// Every member reads the directory's contacts; a payroll's are for its own office to share.
.private_contacts();

fn employees(store: &Store, dsp: &str) -> Result<Vec<Named>> {
    let paycom = store.collector(dsp, paycom::PROVIDER)?;
    let mut employees = if super::people_summary::valid(&paycom)? {
        super::people_summary::employees(&paycom)?
    } else {
        published(&paycom)?
    };
    let mut contacts: BTreeMap<String, (String, String)> = paycom
        .query_as::<(String, String, String)>("SELECT code,phone,email FROM paycom_contacts", [])?
        .into_iter()
        .map(|(code, phone, email)| (code, (phone, email)))
        .collect();
    for employee in &mut employees {
        if let Some((phone, email)) = contacts.remove(&employee.id) {
            employee
                .phones
                .extend(Some(phone).filter(|p| !p.is_empty()));
            employee
                .emails
                .extend(Some(email).filter(|e| !e.is_empty()));
        }
    }
    Ok(employees)
}
/// Everyone the publications list, read from their whole history while its summary is out of
/// date.
fn published(paycom: &Db) -> Result<Vec<Named>> {
    let mut found = roster(paycom)?;
    // Days worked say when an employee was really there; the roster only that they were
    // listed. Worked days replace the roster's wherever there are any.
    for row in paycom.all(
        "SELECT employee_code code,min(date) first,max(date) last FROM timecards \
         WHERE hours>0 GROUP BY employee_code",
        [],
    )? {
        if let Some(entry) = found.get_mut(s(&row, "code")) {
            entry.first_seen = Some(s(&row, "first").to_owned());
            entry.last_seen = Some(s(&row, "last").to_owned());
        }
    }
    Ok(found.into_values().collect())
}
/// The historical roster naming rules, shared with summary publication.
pub(super) fn roster(paycom: &Db) -> Result<BTreeMap<String, Named>> {
    let mut found: BTreeMap<String, Named> = BTreeMap::new();
    // The newest roster names an employee as Paycom lists them now.
    for row in paycom.all(
        "SELECT e.code,e.name,e.department,e.position,substr(p.collected_at,1,10) day,\
         p.active=1 AND e.active=1 listed \
         FROM employees e JOIN publications p ON p.id=e.publication_id \
         ORDER BY p.collected_at,p.id",
        [],
    )? {
        let id = s(&row, "code").trim();
        if id.is_empty() {
            continue;
        }
        let entry = found.entry(id.to_owned()).or_insert_with(|| Named::new(id));
        entry.name = s(&row, "name").to_owned();
        entry.department = Some(s(&row, "department").to_owned()).filter(|d| !d.is_empty());
        entry.position = Some(s(&row, "position").to_owned()).filter(|p| !p.is_empty());
        let day = s(&row, "day");
        entry.seen(day, day);
        entry.listed |= n(&row, "listed") == 1;
    }
    Ok(found)
}
/// When Paycom shows hours, and the days its periods were collected for.
fn workdays(store: &Store, dsp: &str) -> Result<Workdays> {
    let paycom = store.collector(dsp, paycom::PROVIDER)?;
    if super::people_summary::valid(&paycom)? {
        return Ok(Workdays {
            worked: paycom.query_as("SELECT employee_code,date FROM paycom_people_workdays", [])?,
            collected: paycom
                .query_as::<(String,)>("SELECT date FROM paycom_people_collected_days", [])?
                .into_iter()
                .map(|(date,)| date)
                .collect(),
        });
    }
    let worked = paycom.query_as::<(String, String)>(
        "SELECT DISTINCT employee_code,date FROM timecards WHERE hours>0",
        [],
    )?;
    // A period lists every day in it; only the days before it was collected are real.
    let collected = paycom
        .query_as::<(String,)>(
            "SELECT DISTINCT t.date FROM timecards t JOIN publications p ON p.id=t.publication_id \
             WHERE t.date<substr(p.collected_at,1,10)",
            [],
        )?
        .into_iter()
        .map(|(date,)| date)
        .collect();
    Ok(Workdays { worked, collected })
}
fn driver_departments(store: &Store, dsp: &str) -> Result<Option<BTreeSet<String>>> {
    let drivers = crate::backend::settings::driver_departments(store, dsp)?;
    Ok(drivers.map(|list| list.into_iter().collect()))
}

#[cfg(test)]
#[path = "../../tests/backend/punches/people.rs"]
mod tests;
