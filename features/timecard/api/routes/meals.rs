//! Meal comparisons, period gaps and Cortex publications.
use super::{
    MEAL_BREAKS, collecting, day_key, fresh_or_kept, fresh_or_kept_json, page_bounds, sent_period,
    tab,
};
use crate::backend::{TimecardStore, meals::CACHED, settings};
use dispatch_core::{
    Result,
    db::Store,
    foundation::validate as v,
    manifest::people,
    server::http::{
        input::{Input, Reply, descending, optional, optional_text},
        route::Member,
    },
};

pub(super) fn meal_key(db: &Store, c: &Member, input: &Input) -> Result<String> {
    tab(c, MEAL_BREAKS)?;
    day_key(db, c, input)
}

pub(super) fn period_key(db: &Store, c: &Member, input: &Input) -> Result<String> {
    tab(c, MEAL_BREAKS)?;
    let date = v::text(&input.query, "date", 10, 10)?;
    let period = crate::backend::meals::period::gap_period(db, c.dsp_id(), date)?;
    Ok(format!(
        "{}:{}",
        serde_json::to_string(&period)?,
        c.dsp.timezone
    ))
}

pub(super) fn meal_page(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, MEAL_BREAKS)?;
    let q = &input.query;
    v::fields(
        q,
        &[
            "date",
            "q",
            "filter",
            "sort",
            "direction",
            "offset",
            "limit",
        ],
    )?;
    let date = v::text(q, "date", 10, 10)?;
    let search = optional_text(q, "q", 100)?;
    let filter = optional(q, "filter", |q, key| {
        v::choice(q, key, &["all", "late", "different", "missing", "gaps"])
    })?
    .unwrap_or("all");
    let sort = optional(q, "sort", |q, key| {
        v::choice(
            q,
            key,
            &[
                "employee",
                "inDay",
                "outDay",
                "outLunch",
                "inLunch",
                "firstDelivery",
                "lastDelivery",
                "comparison",
            ],
        )
    })?
    .unwrap_or("employee");
    let desc = descending(q)?;
    let (offset, limit) = page_bounds(q)?;
    let load = || {
        let people = people::everyone(db, c.state, c.dsp_id())?;
        db.meal_comparison(c.dsp_id(), date, c.dsp.timezone.as_str(), &people)
    };
    let live = collecting(db, c)?;
    let day = fresh_or_kept(
        c,
        live,
        CACHED,
        format!("meal-table:{date}:{}", c.dsp.timezone),
        load,
    )?;
    let listing: settings::Listing =
        dispatch_core::settings::read(db, c.dsp_id(), &settings::ROSTER)?;
    let query = crate::backend::meals::page::Query {
        search,
        filter,
        sort,
        desc,
        offset,
        limit,
        name_order: listing.name_order.as_str(),
    };
    let ordering = fresh_or_kept(
        c,
        live,
        CACHED,
        format!(
            "meal-order:{date}:{}:{}:{sort}:{desc}",
            c.dsp.timezone, query.name_order
        ),
        || Ok(crate::backend::meals::page::order(&day, &query)),
    )?;
    Reply::of(&crate::backend::meals::page::page(&day, query, &ordering))
}

pub(super) fn meal_comparison(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, MEAL_BREAKS)?;
    v::fields(&input.query, &["date"])?;
    let date = v::text(&input.query, "date", 10, 10)?;
    let load = || {
        let people = people::everyone(db, c.state, c.dsp_id())?;
        db.meal_comparison(c.dsp_id(), date, c.dsp.timezone.as_str(), &people)
    };
    fresh_or_kept_json(
        c,
        collecting(db, c)?,
        CACHED,
        format!("meals:{}:{}:{}", c.dsp_id(), date, c.dsp.timezone),
        load,
    )
}

pub(super) fn meal_period(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, MEAL_BREAKS)?;
    let q = &input.query;
    v::fields(q, &["source", "date", "from", "to"])?;
    let source = v::text(q, "source", 1, 200)?;
    let date = optional(q, "date", |q, key| v::text(q, key, 10, 10))?;
    dispatch_core::ensure(
        date.is_none() || (q.get("from").is_none() && q.get("to").is_none()),
        "invalid_period",
        400,
    )?;
    let requested = if q.get("from").is_some() || q.get("to").is_some() {
        Some(sent_period(q)?)
    } else {
        None
    };
    Reply::of(&db.meal_period(
        c.dsp_id(),
        source,
        date,
        requested.as_ref(),
        c.dsp.timezone.as_str(),
        &*people::everyone(db, c.state, c.dsp_id())?,
    )?)
}

pub(super) fn meal_period_gaps(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, MEAL_BREAKS)?;
    v::fields(&input.query, &["date"])?;
    let date = v::text(&input.query, "date", 10, 10)?;
    let timezone = c.dsp.timezone.as_str();
    let live = collecting(db, c)?;
    let period = crate::backend::meals::period::gap_period(db, c.dsp_id(), date)?;
    let key = format!(
        "meal-period-gaps:{}:{}",
        serde_json::to_string(&period)?,
        timezone
    );
    fresh_or_kept_json(c, live, CACHED, key, || {
        let people = people::everyone(db, c.state, c.dsp_id())?;
        crate::backend::meals::period::gaps_for(db, c.dsp_id(), period, timezone, &people)
    })
}

pub(super) fn cortex_meal_breaks(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    tab(c, MEAL_BREAKS)?;
    v::fields(&input.query, &["date"])?;
    let date = v::text(&input.query, "date", 10, 10)?;
    Ok(Reply::json(db.meal_publications(c.dsp_id(), date)?))
}
