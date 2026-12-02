//! Store Day Tracker core, exposed to the phone app through WebAssembly.
//! All data rules, analytics and file formats live here; the JS layer only draws screens.

pub mod analytics;
pub mod app;
pub mod count;
pub mod date;
pub mod io;
pub mod model;
pub mod sample;
pub mod team;

use serde::Serialize;
use wasm_bindgen::prelude::*;

fn json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("serializing plain data cannot fail")
}

fn err(msg: String) -> JsError {
    JsError::new(&msg)
}

#[wasm_bindgen]
pub struct Tracker {
    app: app::App,
}

#[wasm_bindgen]
impl Tracker {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Tracker {
        Tracker { app: app::App::default() }
    }

    /// Call before each action with the device's local date (YYYY-MM-DD) and ISO timestamp.
    pub fn set_clock(&mut self, today: &str, now: &str) -> Result<(), JsError> {
        self.app.set_clock(today, now).map_err(err)
    }

    pub fn load(&mut self, stored: &str) -> Result<String, JsError> {
        self.app.load(stored).map(|r| json(&r)).map_err(err)
    }
    pub fn save(&self) -> String {
        self.app.save()
    }
    pub fn load_sample(&mut self) {
        self.app.load_sample()
    }
    pub fn clear_all(&mut self) {
        self.app.clear_all()
    }
    pub fn is_sample(&self) -> bool {
        self.app.data.is_sample
    }
    pub fn profile(&self) -> String {
        json(&self.app.data.profile)
    }
    pub fn set_profile(&mut self, profile_json: &str) -> Result<(), JsError> {
        self.app.set_profile(profile_json).map_err(err)
    }
    pub fn ensure_device_id(&mut self, id: &str) -> bool {
        self.app.ensure_device_id(id)
    }
    pub fn analytics(&self) -> String {
        json(&self.app.analytics())
    }

    pub fn upsert_entry(&mut self, date: &str, count: &str, status: &str, note: &str) -> Result<bool, JsError> {
        self.app.upsert_entry(date, count, status, note).map_err(err)
    }
    pub fn get_entry(&self, date: &str) -> String {
        json(&self.app.get_entry(date))
    }
    pub fn delete_entry(&mut self, date: &str) -> String {
        json(&self.app.delete_entry(date))
    }
    pub fn restore_entry(&mut self, entry_json: &str) -> Result<(), JsError> {
        self.app.restore_entry(entry_json).map_err(err)
    }
    pub fn apply_lines(&mut self, text: &str) -> String {
        json(&self.app.apply_lines(text))
    }
    pub fn import_file(&mut self, text: &str, file_name: &str) -> Result<String, JsError> {
        self.app.import(text, file_name).map(|r| json(&r)).map_err(err)
    }
    pub fn export_json(&self) -> String {
        self.app.export_json()
    }
    pub fn export_csv(&self) -> String {
        self.app.export_csv()
    }
    pub fn log_rows(&self, query: &str, status: &str, newest_first: bool) -> String {
        json(&self.app.log_rows(query, status, newest_first))
    }

    pub fn events_for(&self, date: &str) -> String {
        json(&self.app.events_for(date))
    }
    pub fn events_list(&self) -> String {
        json(&self.app.data.events)
    }
    pub fn upsert_event(&mut self, event_json: &str, new_id: &str) -> Result<(), JsError> {
        self.app.upsert_event(event_json, new_id).map_err(err)
    }
    pub fn toggle_event(&mut self, id: &str) {
        self.app.toggle_event(id)
    }
    pub fn delete_event(&mut self, id: &str) {
        self.app.delete_event(id)
    }

    // ---- cigarette / inventory count
    pub fn count_view(&self) -> String {
        json(&self.app.count_view())
    }
    pub fn count_start(&mut self) {
        self.app.count_start()
    }
    pub fn count_enter(&mut self, value: u32) -> Result<(), JsError> {
        self.app.count_enter(value).map_err(err)
    }
    pub fn count_back(&mut self) -> Result<(), JsError> {
        self.app.count_back().map_err(err)
    }
    /// Returns the finished count's id, or "" if it moved on to the next section.
    pub fn count_done_phase(&mut self, new_id: &str) -> Result<String, JsError> {
        self.app.count_done_phase(new_id).map(Option::unwrap_or_default).map_err(err)
    }
    pub fn count_discard(&mut self) {
        self.app.count_discard()
    }
    pub fn count_reopen(&mut self, id: &str) -> Result<(), JsError> {
        self.app.count_reopen(id).map_err(err)
    }
    pub fn count_delete(&mut self, id: &str) {
        self.app.count_delete(id)
    }
    pub fn count_set_phases(&mut self, phases_json: &str) -> Result<(), JsError> {
        self.app.count_set_phases(phases_json).map_err(err)
    }
    pub fn count_csv(&self, id: &str) -> String {
        self.app.count_csv(id).unwrap_or_default()
    }

    // ---- employees (store only)
    /// `day` = checklist day (YYYY-MM-DD) or "" for today.
    pub fn team_view(&self, day: &str) -> Result<String, JsError> {
        self.app.team_view(day).map(|v| json(&v)).map_err(err)
    }
    pub fn team_upsert_employee(&mut self, employee_json: &str, new_id: &str) -> Result<(), JsError> {
        self.app.team_upsert_employee(employee_json, new_id).map_err(err)
    }
    pub fn team_remove_employee(&mut self, id: &str) {
        self.app.team_remove_employee(id)
    }
    pub fn team_upsert_reminder(&mut self, reminder_json: &str, new_id: &str) -> Result<(), JsError> {
        self.app.team_upsert_reminder(reminder_json, new_id).map_err(err)
    }
    pub fn team_toggle_reminder(&mut self, id: &str) {
        self.app.team_toggle_reminder(id)
    }
    pub fn team_delete_reminder(&mut self, id: &str) {
        self.app.team_delete_reminder(id)
    }
    pub fn team_clear_done_reminders(&mut self) -> usize {
        self.app.team_clear_done_reminders()
    }
    pub fn team_set_duties(&mut self, duties_json: &str) -> Result<(), JsError> {
        self.app.team_set_duties(duties_json).map_err(err)
    }
    pub fn team_check(&mut self, day: &str, duty_id: &str, by: &str) -> Result<(), JsError> {
        self.app.team_check(day, duty_id, by).map_err(err)
    }
    pub fn team_uncheck(&mut self, day: &str, duty_id: &str) -> Result<(), JsError> {
        self.app.team_uncheck(day, duty_id).map_err(err)
    }

    pub fn todos_view(&self, filter: &str, sort: &str) -> String {
        json(&self.app.todos_view(filter, sort))
    }
    pub fn upsert_todo(&mut self, todo_json: &str, new_id: &str) -> Result<(), JsError> {
        self.app.upsert_todo(todo_json, new_id).map_err(err)
    }
    pub fn toggle_todo(&mut self, id: &str) {
        self.app.toggle_todo(id)
    }
    pub fn delete_todo(&mut self, id: &str) {
        self.app.delete_todo(id)
    }
    pub fn clear_completed(&mut self) -> usize {
        self.app.clear_completed()
    }
}

impl Default for Tracker {
    fn default() -> Self {
        Self::new()
    }
}
