//! Historical daily sources loaded once for a range, including guarded employee overlays.
use crate::api::types::Timecard;
use dispatch_core::{
    Result,
    db::{Db, FromRow, Row, Store, s},
    ensure,
    foundation::validate,
};
use dispatch_paycom as paycom;
use jiff::ToSpan;
use rusqlite::params;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::Arc};

/// Meal comparisons need every employee for matching, even when no cards are selected.
pub(crate) enum DailyRead {
    Cards,
    WithRoster,
    /// Punches, pay rows, coverage and the published roster, without links or names per day.
    WorkHours,
}

/// Keep pay codes on the same version of the card as its punches, internal to Work Hours.
#[derive(Deserialize)]
pub(crate) struct WorkCard {
    #[serde(flatten)]
    pub card: Timecard,
    #[serde(default, rename = "payRows")]
    pub pay_rows: Vec<paycom::timecards::PayRow>,
    #[serde(skip)]
    pub overlay_at: Option<String>,
}

#[derive(Default)]
pub(crate) struct DailySource {
    pub publication: Option<Value>,
    pub roster: Arc<BTreeMap<String, Value>>,
    pub rows: BTreeMap<String, Value>,
    pub available: bool,
    /// When the newest collection of the day's selected rows was made, or else of its
    /// publication: a period lists every day in it, and only the days up to then are real.
    pub collected_at: Option<String>,
    /// Work Hours reads typed cards directly. Only an overlay changes a card's coverage.
    pub work: BTreeMap<String, WorkCard>,
}

impl DailySource {
    fn overlay(&mut self, row: Value, at: &str, work: bool) -> Result<()> {
        let code = s(&row, "employeeCode").to_owned();
        if work {
            let mut card: WorkCard = serde_json::from_value(row)?;
            card.overlay_at = Some(at.into());
            self.work.insert(code, card);
        } else {
            self.rows.insert(code, row);
        }
        Ok(())
    }
}

// A week's cards can run to thousands of punches. Decode once straight into Punch, and
// skip the employee and source joins needed for the daily table.
struct Published(String, WorkCard);

impl FromRow for Published {
    fn from_row(row: &Row<'_>) -> Result<Self> {
        Ok(Self(
            row.get("publication_id")?,
            WorkCard {
                card: Timecard {
                    employee_code: row.get("employee_code")?,
                    date: row.get("date")?,
                    status: row.get("status")?,
                    hours: row.get("hours")?,
                    punches: serde_json::from_str(&row.get::<String>("punches")?)?,
                    source_url: None,
                },
                pay_rows: row
                    .get::<Option<String>>("pay_rows")?
                    .as_deref()
                    .map(serde_json::from_str)
                    .transpose()?
                    .unwrap_or_default(),
                overlay_at: None,
            },
        ))
    }
}

pub(crate) fn daily_sources(
    store: &Store,
    id: &str,
    from: &str,
    to: &str,
    codes: Option<&[String]>,
    read: DailyRead,
) -> Result<BTreeMap<String, DailySource>> {
    validate::date(from)?;
    validate::date(to)?;
    ensure(from <= to, "invalid_date", 400)?;
    let first = dispatch_core::foundation::clock::date(from).unwrap();
    let last = dispatch_core::foundation::clock::date(to).unwrap();
    let db = store.collector(id, paycom::PROVIDER)?;
    let publications = db.all(
        "SELECT id,period_from,period_to,collected_at FROM publications \
         WHERE period_from<=? AND period_to>=? ORDER BY collected_at DESC,id DESC LIMIT ?",
        params![to, from, if from == to { 1 } else { -1 }],
    )?;
    let mut days = BTreeMap::new();
    for day in first.series(1.day()).take_while(|day| *day <= last) {
        let day = day.to_string();
        let publication = publications
            .iter()
            .find(|p| s(p, "period_from") <= day.as_str() && s(p, "period_to") >= day.as_str())
            .map(|p| json!({"id":p["id"],"collected_at":p["collected_at"]}));
        days.insert(
            day,
            DailySource {
                available: publication.is_some(),
                collected_at: publication
                    .as_ref()
                    .map(|p| s(p, "collected_at").to_owned()),
                publication,
                ..DailySource::default()
            },
        );
    }
    let ids: std::collections::BTreeSet<&str> = days
        .values()
        .filter_map(|source| source.publication.as_ref().map(|p| s(p, "id")))
        .collect();
    let ids = serde_json::to_string(&ids)?;
    let with_roster = matches!(read, DailyRead::WithRoster);
    let work = matches!(read, DailyRead::WorkHours);
    if with_roster || work {
        load_rosters(&db, &ids, &mut days)?;
    }
    // None selects every card. An empty selection still needs coverage from syncs and live runs.
    let selected = codes.map(serde_json::to_string).transpose()?;
    if work {
        for Published(publication, entry) in db.query_as::<Published>(
            "SELECT publication_id,employee_code,date,hours,status,punches,pay_rows FROM timecards \
             LEFT JOIN timecard_pay_rows USING (publication_id,employee_code,date) \
             WHERE publication_id IN (SELECT value FROM json_each(?1)) AND date BETWEEN ?2 AND ?3 \
             AND (?4 IS NULL OR employee_code IN (SELECT value FROM json_each(?4)))",
            params![ids, from, to, selected],
        )? {
            if let Some(source) = days.get_mut(&entry.card.date)
                && source
                    .publication
                    .as_ref()
                    .is_some_and(|p| p["id"] == publication)
            {
                source.work.insert(entry.card.employee_code.clone(), entry);
            }
        }
    } else if !matches!(codes, Some([])) {
        for mut row in super::daily::cards(
            &db,
            "SELECT t.publication_id,t.employee_code employeeCode,e.name,e.department,e.station,\
             t.date,t.hours,t.status,t.punches,u.url sourceUrl FROM timecards t \
             JOIN employees e ON e.publication_id=t.publication_id AND e.code=t.employee_code \
             LEFT JOIN timecard_sources u ON u.publication_id=t.publication_id AND u.employee_code=t.employee_code \
             WHERE t.publication_id IN (SELECT value FROM json_each(?1)) AND t.date BETWEEN ?2 AND ?3 \
             AND (?4 IS NULL OR t.employee_code IN (SELECT value FROM json_each(?4)))",
            params![ids, from, to, selected],
        )? {
            let Some(source) = days.get_mut(s(&row, "date")) else {
                continue;
            };
            if source
                .publication
                .as_ref()
                .is_none_or(|p| p["id"] != row["publication_id"])
            {
                continue;
            }
            row.as_object_mut().unwrap().remove("publication_id");
            source.rows.insert(s(&row, "employeeCode").to_owned(), row);
        }
    }
    let wanted = |code: &str| codes.is_none_or(|codes| codes.iter().any(|c| c == code));
    for sync in db.all(
        "SELECT period_from,period_to,collected_at,data FROM employee_timecard_syncs \
         WHERE period_from<=? AND period_to>=? ORDER BY collected_at,employee_code",
        [to, from],
    )? {
        let data: Value = serde_json::from_str(s(&sync, "data"))?;
        let employee = &data["employees"][0];
        let code = s(employee, "code");
        let cards: BTreeMap<_, _> = super::sync::synced_cards(&data)
            .into_iter()
            .map(|card| (s(&card, "date").to_owned(), card))
            .collect();
        for (date, source) in &mut days {
            if date.as_str() < s(&sync, "period_from")
                || date.as_str() > s(&sync, "period_to")
                || s(&sync, "collected_at")
                    < source
                        .publication
                        .as_ref()
                        .map_or("", |p| s(p, "collected_at"))
            {
                continue;
            }
            if with_roster {
                Arc::make_mut(&mut source.roster)
                    .insert(code.into(), json!({"code":code,"name":employee["name"]}));
            }
            if let Some(card) = cards.get(date) {
                source.available = true;
                if wanted(code) {
                    let mut card = card.clone();
                    if !work {
                        for key in ["name", "department", "station"] {
                            card[key] = employee[key].clone();
                        }
                    }
                    source.overlay(card, s(&sync, "collected_at"), work)?;
                    source.collected_at = Some(s(&sync, "collected_at").to_owned());
                }
            }
        }
    }
    let now = dispatch_core::db::iso();
    for (date, live) in store.live_days(id, paycom::PROVIDER, from, to, codes)? {
        let Some(source) = days.get_mut(&date) else {
            continue;
        };
        source.available |= live.available;
        for (metadata, items) in live.runs {
            if with_roster {
                for employee in metadata["roster"].as_array().into_iter().flatten() {
                    Arc::make_mut(&mut source.roster).insert(
                        s(employee, "code").to_owned(),
                        json!({"code":employee["code"],"name":employee["name"]}),
                    );
                }
            }
            // A resumed page can predate midnight even when read the next morning.
            let at = if work {
                s(&metadata, "collectedAt")
            } else {
                &now
            };
            if !items.is_empty() {
                source.collected_at = (!at.is_empty()).then(|| at.to_owned());
            }
            for row in items {
                source.overlay(row, at, work)?;
            }
        }
    }
    Ok(days)
}

fn load_rosters(db: &Db, ids: &str, days: &mut BTreeMap<String, DailySource>) -> Result<()> {
    let mut rosters: BTreeMap<String, BTreeMap<String, Value>> = BTreeMap::new();
    for mut row in db.all(
        "SELECT publication_id,code,name FROM employees \
         WHERE publication_id IN (SELECT value FROM json_each(?)) ORDER BY code",
        [ids],
    )? {
        let publication = s(&row, "publication_id").to_owned();
        row.as_object_mut().unwrap().remove("publication_id");
        rosters
            .entry(publication)
            .or_default()
            .insert(s(&row, "code").to_owned(), row);
    }
    let rosters: BTreeMap<_, _> = rosters
        .into_iter()
        .map(|(id, roster)| (id, Arc::new(roster)))
        .collect();
    for source in days.values_mut() {
        if let Some(roster) = source
            .publication
            .as_ref()
            .and_then(|p| rosters.get(s(p, "id")))
        {
            source.roster = roster.clone();
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/backend/punches/range.rs"]
mod tests;
