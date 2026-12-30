//! Timecard's API: its routes, and what they answer with: Paycom's timecards and how their
//! punches are assessed, the meal breaks Cortex reports beside them, and the page's settings.
pub(crate) mod assessment;
pub(crate) mod employee_sync;
pub(crate) mod meals;
pub(crate) mod routes;
pub(crate) mod settings;
pub(crate) mod status;
pub(crate) mod types;
pub(crate) mod work_hours;
