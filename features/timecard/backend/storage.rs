//! What Timecard reads and writes for a DSP, as one extension of the store: Paycom's
//! employees and timecards, and the meal breaks Cortex reports. Each method is
//! written beside the rest of its part of Timecard.
use crate::api::{
    employee_sync::EmployeeSyncStatus,
    meals::{MealComparison, MealPeriod, MealPeriodGaps},
    status::DailySyncStatus,
    types::{DailyTimecards, EmployeeTimecardResponse, EmployeesResponse},
};
use dispatch_core::{Result, accounts::Asker, db::Store, manifest::people::Everyone};
use dispatch_cortex::{discovery::Scope, meals::Capture};
use dispatch_paycom::timecards::EmployeeTimecardPeriod;
use serde_json::Value;
use std::collections::BTreeMap;

pub trait TimecardStore {
    fn employee_sync_status(
        &self,
        id: &str,
        period: &EmployeeTimecardPeriod,
        request_id: Option<&str>,
    ) -> Result<EmployeeSyncStatus>;
    fn enqueue_employee_sync(
        &self,
        id: &str,
        actor: Asker<'_>,
        key: &str,
        period: &EmployeeTimecardPeriod,
    ) -> Result<EmployeeSyncStatus>;
    fn timecard_period(
        &self,
        id: &str,
        code: Option<&str>,
        date: Option<&str>,
        requested: Option<&EmployeeTimecardPeriod>,
    ) -> Result<EmployeeTimecardPeriod>;
    fn meal_period(
        &self,
        id: &str,
        source: &str,
        date: Option<&str>,
        requested: Option<&EmployeeTimecardPeriod>,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealPeriod>;
    fn gap_period(&self, id: &str, date: &str) -> Result<Option<EmployeeTimecardPeriod>>;
    fn meal_period_gaps(
        &self,
        id: &str,
        period: Option<EmployeeTimecardPeriod>,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealPeriodGaps>;
    fn daily_timecards(
        &self,
        id: &str,
        date: &str,
        sort: &str,
        desc: bool,
    ) -> Result<DailyTimecards>;
    fn daily_timecards_range(
        &self,
        id: &str,
        from: &str,
        to: &str,
        sort: &str,
        desc: bool,
        codes: Option<&[String]>,
    ) -> Result<BTreeMap<String, DailyTimecards>>;
    fn timecard_employees(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        limit: Option<usize>,
        desc: bool,
        active: Option<bool>,
    ) -> Result<EmployeesResponse>;
    fn publish_timecards(&self, id: &str, value: &Value) -> Result<Value>;
    fn enqueue_timecards(&self, id: &str, actor: Option<Asker<'_>>, key: &str) -> Result<Value>;
    fn enqueue_paycom_date(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        date: &str,
    ) -> Result<Value>;
    fn enqueue_employee_timecard(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        code: &str,
        period: &EmployeeTimecardPeriod,
    ) -> Result<Value>;
    fn employee_timecard(
        &self,
        id: &str,
        code: &str,
        requested: Option<&EmployeeTimecardPeriod>,
    ) -> Result<EmployeeTimecardResponse>;
    /// A day's meal breaks, each driver joined to their employee as `people` finds them.
    fn meal_comparison(
        &self,
        id: &str,
        date: &str,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealComparison>;
    fn meal_comparisons(
        &self,
        id: &str,
        from: &str,
        to: &str,
        timezone: &str,
        selected: Option<&[String]>,
        people: &Everyone,
    ) -> Result<BTreeMap<String, MealComparison>>;
    fn publish_meals(
        &self,
        dsp: &str,
        job: &str,
        capture: &Capture,
        expected: &Scope,
    ) -> Result<Value>;
    fn meal_publications(&self, dsp: &str, date: &str) -> Result<Value>;
    fn meal_sync_status(&self, id: &str, date: &str) -> Result<DailySyncStatus>;
    fn enqueue_meals(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        scope: &Scope,
    ) -> Result<Value>;
    fn enqueue_meal_sync(&self, id: &str, actor: Asker<'_>, key: &str, date: &str)
    -> Result<Value>;
}
impl TimecardStore for Store {
    fn employee_sync_status(
        &self,
        id: &str,
        period: &EmployeeTimecardPeriod,
        request_id: Option<&str>,
    ) -> Result<EmployeeSyncStatus> {
        super::meals::employee_sync::employee_sync_status(self, id, period, request_id)
    }
    fn enqueue_employee_sync(
        &self,
        id: &str,
        actor: Asker<'_>,
        key: &str,
        period: &EmployeeTimecardPeriod,
    ) -> Result<EmployeeSyncStatus> {
        super::meals::employee_sync::enqueue_employee_sync(self, id, actor, key, period)
    }
    fn timecard_period(
        &self,
        id: &str,
        code: Option<&str>,
        date: Option<&str>,
        requested: Option<&EmployeeTimecardPeriod>,
    ) -> Result<EmployeeTimecardPeriod> {
        super::punches::timecards::timecard_period(self, id, code, date, requested)
    }
    fn meal_period(
        &self,
        id: &str,
        source: &str,
        date: Option<&str>,
        requested: Option<&EmployeeTimecardPeriod>,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealPeriod> {
        super::meals::period::meal_period(self, id, source, date, requested, timezone, people)
    }
    fn gap_period(&self, id: &str, date: &str) -> Result<Option<EmployeeTimecardPeriod>> {
        super::meals::period::gap_period(self, id, date)
    }
    fn meal_period_gaps(
        &self,
        id: &str,
        period: Option<EmployeeTimecardPeriod>,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealPeriodGaps> {
        super::meals::period::meal_period_gaps(self, id, period, timezone, people)
    }
    fn daily_timecards(
        &self,
        id: &str,
        date: &str,
        sort: &str,
        desc: bool,
    ) -> Result<DailyTimecards> {
        super::punches::daily::daily_timecards(self, id, date, sort, desc)
    }
    fn daily_timecards_range(
        &self,
        id: &str,
        from: &str,
        to: &str,
        sort: &str,
        desc: bool,
        codes: Option<&[String]>,
    ) -> Result<BTreeMap<String, DailyTimecards>> {
        super::punches::daily::daily_timecards_range(self, id, from, to, sort, desc, codes)
    }
    fn timecard_employees(
        &self,
        id: &str,
        query: &str,
        offset: usize,
        limit: Option<usize>,
        desc: bool,
        active: Option<bool>,
    ) -> Result<EmployeesResponse> {
        super::punches::employees::timecard_employees(self, id, query, offset, limit, desc, active)
    }
    fn publish_timecards(&self, id: &str, value: &Value) -> Result<Value> {
        super::punches::publication::publish_timecards(self, id, value)
    }
    fn enqueue_timecards(&self, id: &str, actor: Option<Asker<'_>>, key: &str) -> Result<Value> {
        super::punches::queue::enqueue_timecards(self, id, actor, key)
    }
    fn enqueue_paycom_date(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        date: &str,
    ) -> Result<Value> {
        super::punches::queue::enqueue_paycom_date(self, id, actor, key, date)
    }
    fn enqueue_employee_timecard(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        code: &str,
        period: &EmployeeTimecardPeriod,
    ) -> Result<Value> {
        super::punches::queue::enqueue_employee_timecard(self, id, actor, key, code, period)
    }
    fn employee_timecard(
        &self,
        id: &str,
        code: &str,
        requested: Option<&EmployeeTimecardPeriod>,
    ) -> Result<EmployeeTimecardResponse> {
        super::punches::timecards::employee_timecard(self, id, code, requested)
    }
    fn meal_comparison(
        &self,
        id: &str,
        date: &str,
        timezone: &str,
        people: &Everyone,
    ) -> Result<MealComparison> {
        super::meals::comparison::meal_comparison(self, id, date, timezone, people)
    }
    fn meal_comparisons(
        &self,
        id: &str,
        from: &str,
        to: &str,
        timezone: &str,
        selected: Option<&[String]>,
        people: &Everyone,
    ) -> Result<BTreeMap<String, MealComparison>> {
        super::meals::comparison::meal_comparisons(self, id, from, to, timezone, selected, people)
    }
    fn publish_meals(
        &self,
        dsp: &str,
        job: &str,
        capture: &Capture,
        expected: &Scope,
    ) -> Result<Value> {
        super::meals::publish_meals(self, dsp, job, capture, expected)
    }
    fn meal_publications(&self, dsp: &str, date: &str) -> Result<Value> {
        super::meals::meal_publications(self, dsp, date)
    }
    fn meal_sync_status(&self, id: &str, date: &str) -> Result<DailySyncStatus> {
        super::meals::sync::meal_sync_status(self, id, date)
    }
    fn enqueue_meals(
        &self,
        id: &str,
        actor: Option<Asker<'_>>,
        key: &str,
        scope: &Scope,
    ) -> Result<Value> {
        super::meals::sync::enqueue_meals(self, id, actor, key, scope)
    }
    fn enqueue_meal_sync(
        &self,
        id: &str,
        actor: Asker<'_>,
        key: &str,
        date: &str,
    ) -> Result<Value> {
        super::meals::sync::enqueue_meal_sync(self, id, actor, key, date)
    }
}
