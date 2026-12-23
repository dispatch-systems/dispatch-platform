//! What Automations's endpoints answer with. Each type is written to TypeScript in
//! `generated/`, which `client.ts` imports.
use dispatch_core::text_enum;
use serde::Serialize;

/// `GET /api/dsp/automations`: the DSP's automations, and the templates one is made from.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct AutomationsOverview {
    pub automations: Vec<Automation>,
    pub templates: Vec<Template>,
    /// The DSP's connected phones, one of which an automation sends from.
    pub phones: Vec<Phone>,
    pub workspaces: Vec<Workspace>,
    pub may_chat: bool,
}

/// One of the DSP's connected phones.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Phone {
    pub id: String,
    pub name: String,
    pub number: String,
    pub online: bool,
    /// Whether the member reading may text from it themselves, so may send a test from it.
    pub may_text: bool,
}

/// An automation, as its card and its editor show it.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Automation {
    pub id: String,
    pub template: String,
    pub name: String,
    pub enabled: bool,
    /// When it sends each day, HH:MM in the DSP's own time.
    pub send_at: String,
    pub backups: bool,
    /// The connected phone it sends from, by its ID: empty with none chosen.
    pub phone: String,
    pub options: Options,
    pub message: String,
    /// When it sends next, in milliseconds: none while it's off.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub next_at: Option<i64>,
    pub last: Option<LastRun>,
}

/// An automation's run, and how many it reached so far.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct LastRun {
    /// The day it ran, YYYY-MM-DD.
    pub day: String,
    pub status: RunStatus,
    /// Why it was skipped.
    pub reason: Option<String>,
    /// How many it asked Dispatch Phone to text, of how many were scheduled.
    pub asked: usize,
    pub total: usize,
    pub delivered: usize,
    pub failed: usize,
    pub sent: usize,
    /// How many are still to go.
    pub pending: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Reading,
    Sent,
    Skipped,
}

/// The days a template's message is about, counted from the day it sends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "snake_case")]
pub enum Covers {
    Tomorrow,
    /// The Sunday after that day through its Saturday.
    NextWeek,
    /// That day through the Saturday of its week.
    ThisWeek,
}
impl Covers {
    /// Whether it sends once a week, on a chosen weekday, listing each shift of its days.
    pub fn weekly(self) -> bool {
        self != Self::Tomorrow
    }
}

/// A template, as the templates' page lists it and a new automation starts from it.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Template {
    pub id: String,
    pub name: String,
    pub group: String,
    pub covers: Covers,
    pub send_at: String,
    /// The weekday a weekly one sends on until changed, Sunday as 0.
    pub weekday: u8,
    pub message: String,
    pub words: Vec<Word>,
    /// Its message as it would read to someone.
    pub sample: String,
}

/// A word a message may hold, as `{id}`, shown by `label`.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Word {
    pub id: String,
    pub label: String,
}

/// `GET /api/dsp/automations/preview`: whom a message would go to for the selected schedule, and how it would
/// read to each.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// Whether this schedule and draft can be used in a test sent right now.
    pub can_test: bool,
    /// First day of the selected schedule, YYYY-MM-DD in the DSP's own time.
    pub day: String,
    /// Whether Schedules has read a schedule holding it: `people` is empty while it hasn't.
    pub read: bool,
    pub incomplete: bool,
    pub end: String,
    pub people: Vec<PreviewPerson>,
    /// How the message reads with the sample's words, shown while `people` is empty.
    pub example: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct PreviewPerson {
    /// Binds an employee test to the schedule, text and contacts reviewed.
    pub revision: String,
    pub name: String,
    pub code: Option<String>,
    pub photo: Option<String>,
    /// When their shift starts, as "10:20 AM".
    pub start: String,
    /// Whether the DSP has a number to text them at.
    pub has_number: bool,
    /// Why no SMS destination can be offered, without revealing any other person's details.
    pub number_issue: Option<String>,
    /// Conflicts by signed selector, never offered as selectable numbers.
    pub blocked_numbers: std::collections::BTreeMap<String, &'static str>,
    pub numbers: Vec<Contact>,
    pub accounts: Vec<Contact>,
    pub shifts: usize,
    pub text: String,
}

/// `GET /api/dsp/automations/{id}/runs`: its latest runs, the latest first.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct History {
    pub runs: Vec<Run>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub manual_by: Option<String>,
    #[serde(flatten)]
    pub went: LastRun,
}

/// `GET /api/dsp/automations/{id}/runs/{run}`: one of its runs, with each person it wrote to.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct RunDetails {
    pub run: Run,
    /// How long its last message still has to wait, unless nothing says.
    pub eta_seconds: Option<usize>,
    pub texts: Vec<SentText>,
}

text_enum! {
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    #[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
    /// How a message goes to its person: `Fallback` is a text to someone with no Slack account.
    pub enum Channel {
        Sms => "sms",
        Slack => "slack",
        Fallback => "fallback",
    }
}

/// Someone a run wrote to, and how their text went.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct SentText {
    pub name: String,
    pub body: String,
    pub outcome: TextOutcome,
    pub channel: Channel,
    /// Why it failed, as Dispatch Phone says.
    pub reason: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "snake_case")]
pub enum TextOutcome {
    Waiting,
    Sending,
    Sent,
    Delivered,
    Failed,
    /// The DSP has no number for them.
    NoNumber,
    /// Dispatch Phone took no text for them.
    Refused,
    /// Dispatch Phone is off, so how it went can't be read.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct Options {
    pub weekday: u8,
    pub names: bool,
    pub days_off: bool,
    pub delivery: Destination,
    pub overrides: Vec<Override>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Destination {
    pub method: Method,
    pub team: String,
    pub sender: String,
    pub phone: String,
    pub number: String,
    pub account: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Override {
    pub code: String,
    pub delivery: Destination,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub enum Method {
    #[default]
    Sms,
    Slack,
    Fallback,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Workspace {
    pub id: String,
    pub name: String,
    pub members: Vec<Contact>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Contact {
    pub id: String,
    pub label: String,
    pub team: String,
}

/// A freshly read schedule. Only the listed employee codes may be confirmed.
#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
pub struct RunReview {
    pub revision: String,
    pub day: String,
    pub end: String,
    pub people: Vec<RunRecipient>,
}

#[derive(Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/automations/api/generated/"))]
pub struct RunRecipient {
    pub code: Option<String>,
    pub name: String,
    pub body: String,
    pub channel: Channel,
    pub sender: String,
    pub destination: String,
    pub offline: bool,
    pub skipped: Option<String>,
    // The exact address matters even when two numbers have the same last four digits.
    #[serde(skip)]
    pub address: String,
}
