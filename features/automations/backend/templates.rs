//! The templates an automation is made from, and how one's message is written out for a person:
//! each `{word}` it holds replaced by what it stands for of them.
use crate::api::types::Covers;
use dispatch_core::{Error, Result};
use jiff::civil::Date;

/// The longest message an automation may hold, in characters, before it's written out.
pub const MOST_MESSAGE: usize = 600;

/// A template: what an automation made from it sends, to whom, as it starts out.
pub struct Template {
    pub id: &'static str,
    pub name: &'static str,
    /// The section of the templates' page it's listed under.
    pub group: &'static str,
    pub covers: Covers,
    /// When one made from it sends, until changed: HH:MM, in the DSP's own time.
    pub send_at: &'static str,
    /// The weekday a weekly one sends on, until changed: Sunday as 0.
    pub weekday: u8,
    pub message: &'static str,
    /// The words its message may hold, each with the name the page shows it by.
    pub words: &'static [(&'static str, &'static str)],
}

/// Texts everyone scheduled tomorrow, the evening before.
pub const SHIFT_REMINDER: Template = Template {
    id: "shift_reminder",
    name: "Shift reminder",
    group: "Schedule",
    covers: Covers::Tomorrow,
    send_at: "18:00",
    weekday: 0,
    message: "Hi {first_name}, you're scheduled tomorrow, {day}. Your shift starts at {shift_start}.",
    words: &[
        ("first_name", "First name"),
        ("day", "Day"),
        ("shift_start", "Shift start"),
        ("shift_name", "Shift name"),
    ],
};
/// The words a weekly message may hold.
const WEEK_WORDS: &[(&str, &str)] = &[
    ("first_name", "First name"),
    ("week_dates", "Week dates"),
    ("weekly_schedule", "Weekly schedule"),
];
/// Texts everyone scheduled next week their shifts of it. Its ID is the name it first had.
pub const NEXT_WEEK: Template = Template {
    id: "weekly_schedule",
    name: "Next week's schedule",
    group: "Schedule",
    covers: Covers::NextWeek,
    send_at: "18:00",
    weekday: 5,
    message: "Hi {first_name}! Your shifts for {week_dates}\n\n{weekly_schedule}",
    words: WEEK_WORDS,
};
/// Texts everyone scheduled from the day it sends through Saturday their shifts of those days.
pub const THIS_WEEK: Template = Template {
    id: "this_week_schedule",
    name: "This week's schedule",
    group: "Schedule",
    covers: Covers::ThisWeek,
    send_at: "07:00",
    weekday: 0,
    message: "Hi {first_name}! Your shifts this week, {week_dates}\n\n{weekly_schedule}",
    words: WEEK_WORDS,
};
pub const TEMPLATES: &[&Template] = &[&SHIFT_REMINDER, &NEXT_WEEK, &THIS_WEEK];

/// The template `id` names: refused as `invalid_input` for none.
pub fn template(id: &str) -> Result<&'static Template> {
    TEMPLATES
        .iter()
        .copied()
        .find(|template| template.id == id)
        .ok_or_else(|| Error::new("invalid_input", 400))
}

/// The days the template `id` names covers: refused as `invalid_input` for one this version
/// doesn't know, as a newer one's is after a rollback, so it is never run as a daily reminder.
pub fn covers(id: &str) -> Result<Covers> {
    template(id).map(|template| template.covers)
}
/// Whether the template `id` names sends once a week.
pub fn weekly(id: &str) -> bool {
    covers(id).is_ok_and(Covers::weekly)
}

/// What a message's words stand for, of one person's shift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub first_name: String,
    pub day: String,
    pub shift_start: String,
    pub shift_name: String,
    pub week_dates: String,
    pub weekly_schedule: String,
}
impl Words {
    fn of(&self, word: &str) -> Option<&str> {
        Some(match word {
            "week_dates" => &self.week_dates,
            "weekly_schedule" => &self.weekly_schedule,
            "first_name" => &self.first_name,
            "day" => &self.day,
            "shift_start" => &self.shift_start,
            "shift_name" => &self.shift_name,
            _ => return None,
        })
    }
}

/// `message` written out with `words`: a `{word}` it doesn't know is left as written.
pub fn written(message: &str, words: &Words) -> String {
    let mut out = String::with_capacity(message.len());
    let mut rest = message;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after
            .find('}')
            .and_then(|close| Some((close, words.of(&after[..close])?)))
        {
            Some((close, value)) => {
                out.push_str(value);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The first of a person's names, as a text greets them.
pub fn first_name(name: &str) -> String {
    name.split_whitespace().next().unwrap_or(name).to_owned()
}
/// A day by its name, as "Thursday".
pub fn day_name(day: Date) -> String {
    day.strftime("%A").to_string()
}
/// A time of day, in minutes after midnight, as "10:20 AM".
pub fn time_of_day(minute: i64) -> String {
    let (hour, minute) = (minute.rem_euclid(1440) / 60, minute.rem_euclid(60));
    let half = if hour < 12 { "AM" } else { "PM" };
    format!("{}:{minute:02} {half}", (hour + 11) % 12 + 1)
}
/// A time of day written HH:MM, in minutes after midnight: refused as `invalid_input` otherwise.
pub fn minutes(time: &str) -> Result<i64> {
    let parsed = time.split_once(':').and_then(|(hour, minute)| {
        let well_formed = time.len() == 5 && time.bytes().all(|b| b == b':' || b.is_ascii_digit());
        let (hour, minute) = (hour.parse::<i64>().ok()?, minute.parse::<i64>().ok()?);
        (well_formed && hour < 24 && minute < 60).then_some(hour * 60 + minute)
    });
    parsed.ok_or_else(|| Error::new("invalid_input", 400))
}

#[cfg(test)]
#[path = "../tests/backend/templates.rs"]
mod tests;
