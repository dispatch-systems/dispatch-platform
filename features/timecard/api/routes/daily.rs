//! Daily timecard pages and punches, sharing one cached day.
use super::{DAILY, collecting, day_key, fresh_or_kept, page_bounds, tab};
use crate::{
    api::types::{DailyTimecardPage, DailyTimecards},
    backend::TimecardStore,
};
use dispatch_core::{
    Error, Result,
    db::Store,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply, descending, optional},
        route::Member,
    },
};

pub(super) fn work_hours(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    use crate::backend::work_hours;
    use dispatch_core::{foundation::clock, manifest::people};
    tab(c, "timecard.work_hours")?;
    v::fields(&input.query, &["date"])?;
    let zone = clock::zone(&c.dsp.timezone)?;
    let today = clock::today(&zone);
    let date = v::text(&input.query, "date", 10, 10)?;
    dispatch_core::ensure(date == today.to_string(), "invalid_date", 400)?;
    let dsp = c.dsp_id();
    let schedules = c.has("shifts");
    let live = db.any_active_job(dsp, &[dispatch_paycom::timecards::JOB_KIND])?;
    super::fresh_or_kept_json(
        c,
        live,
        work_hours::CACHED,
        format!("{today}:{}:{schedules}", c.dsp.timezone),
        || {
            let everyone = people::everyone(db, c.state, dsp)?;
            work_hours::read(db, dsp, &everyone, today, &zone, schedules)
        },
    )
}

const SORTS: &[&str] = &[
    "name",
    "hours",
    "inDay",
    "outLunch",
    "inLunch",
    "outDay",
    "totalHours",
    "condition",
];

pub(super) fn daily_key(db: &Store, c: &Member, input: &Input) -> Result<String> {
    tab(c, DAILY)?;
    day_key(db, c, input)
}

pub(super) fn timecards(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, DAILY)?;
    let q = &input.query;
    v::fields(q, &["date", "sort", "direction"])?;
    let sort = optional(q, "sort", |q, key| v::choice(q, key, SORTS))?.unwrap_or("name");
    let date = v::text(q, "date", 10, 10)?;
    Reply::of(&db.daily_timecards(c.dsp_id(), date, sort, descending(q)?)?)
}

pub(super) fn timecard_page(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, DAILY)?;
    let q = &input.query;
    v::fields(q, &["date", "sort", "direction", "offset", "limit"])?;
    let date = v::text(q, "date", 10, 10)?;
    let sort = optional(q, "sort", |q, key| v::choice(q, key, SORTS))?.unwrap_or("name");
    let desc = descending(q)?;
    let (offset, limit) = page_bounds(q)?;
    let day = cached_daily(db, c, date, sort, desc)?;
    if offset == 0 && limit.is_none_or(|limit| limit >= day.rows.len()) {
        return Reply::of(&complete_page(&day));
    }
    Reply::of(&DailyTimecardPage {
        total: day.rows.len(),
        timecards: DailyTimecards {
            rows: day
                .rows
                .iter()
                .skip(offset)
                .take(limit.unwrap_or(usize::MAX))
                .cloned()
                .collect(),
            available: day.available,
            collected_at: day.collected_at.clone(),
        },
    })
}

/// The same wire format as DailyTimecardPage, borrowing every card and its punches.
fn complete_page(timecards: &DailyTimecards) -> impl serde::Serialize {
    #[derive(serde::Serialize)]
    struct CompletePage<'a> {
        #[serde(flatten)]
        timecards: &'a DailyTimecards,
        total: usize,
    }
    CompletePage {
        timecards,
        total: timecards.rows.len(),
    }
}

pub(super) fn daily_punches(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, DAILY)?;
    v::fields(&input.query, &["date"])?;
    let date = v::text(&input.query, "date", 10, 10)?;
    let day = cached_daily(db, c, date, "name", false)?;
    let card = day
        .rows
        .iter()
        .find(|row| row.card.employee_code == input.param("code"))
        .ok_or_else(|| Error::new("not_found", 404))?;
    Reply::of(card)
}

fn cached_daily(
    db: &Store,
    c: &Member,
    date: &str,
    sort: &str,
    desc: bool,
) -> Result<std::sync::Arc<DailyTimecards>> {
    let load = || db.daily_timecards(c.dsp_id(), date, sort, desc);
    fresh_or_kept(
        c,
        collecting(db, c)?,
        crate::backend::punches::daily::CACHED,
        format!("{date}:{sort}:{desc}"),
        load,
    )
}

#[cfg(test)]
#[path = "../../tests/backend/daily.rs"]
mod tests;
