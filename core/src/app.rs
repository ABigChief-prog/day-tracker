//! Application state and every operation the UI can perform. Pure Rust (no JS types),
//! so it is fully unit-testable on the desktop and reusable by a future sync server.

use crate::analytics::{self, EventBrief};
use crate::date::Date;
use crate::io::{self, Issue, Parsed};
use crate::model::*;
use crate::sample;
use serde::Serialize;
use serde_json::Value;
use std::cmp::Reverse;

pub struct App {
    pub data: Data,
    pub today: Date,
    pub now: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub format: &'static str,
    pub entries: usize,
    pub events: usize,
    pub todos: usize,
    pub counts: usize,
    pub issues: Vec<Issue>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogRow<'a> {
    pub date: Date,
    pub weekday: &'static str,
    pub count: u32,
    pub status: Status,
    pub note: &'a str,
    pub events: Vec<EventBrief>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoRow<'a> {
    #[serde(flatten)]
    pub todo: &'a Todo,
    /// "overdue" | "today" | "upcoming" | "none" | "done"
    pub due_state: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoView<'a> {
    pub items: Vec<TodoRow<'a>>,
    pub active: usize,
    pub completed: usize,
    pub due_now: usize,
}

impl Default for App {
    fn default() -> Self {
        App { data: Data::default(), today: Date::from_ymd(2026, 1, 1).unwrap(), now: String::new() }
    }
}

impl App {
    pub fn set_clock(&mut self, today: &str, now: &str) -> Result<(), String> {
        self.today = Date::parse_iso(today).ok_or("Device date is invalid")?;
        self.now = clip(now, 40);
        Ok(())
    }

    /// Real counts replace the demo data instead of mixing with it.
    /// A cigarette count already done in demo mode is real work, so it survives.
    fn go_live(&mut self) {
        if self.data.is_sample {
            let mut count = std::mem::take(&mut self.data.count);
            count.history.retain(|r| !r.id.starts_with(sample::SAMPLE_COUNT_PREFIX));
            let team = std::mem::take(&mut self.data.team); // employees are never demo data
            self.clear_all();
            self.data.count = count;
            self.data.team = team;
        }
    }

    // ------------------------------------------------------------ persistence

    pub fn load(&mut self, json: &str) -> Result<ImportReport, String> {
        let p = io::parse_json(json, &self.now)?;
        let report = report_of(&p);
        let mut data = Data {
            is_sample: p.is_sample.unwrap_or(false),
            profile: p.profile.unwrap_or_default(),
            events: p.events.unwrap_or_default(),
            todos: p.todos.unwrap_or_default(),
            count: p.count.unwrap_or_default(),
            team: p.team.unwrap_or_default(),
            ..Default::default()
        };
        for e in p.entries {
            data.entries.insert(e.date, e);
        }
        self.data = data;
        Ok(report)
    }

    pub fn save(&self) -> String {
        self.data.to_json(&self.now, false)
    }

    pub fn load_sample(&mut self) {
        let profile = std::mem::take(&mut self.data.profile);
        let phases = std::mem::take(&mut self.data.count.phases);
        let team = std::mem::take(&mut self.data.team);
        self.data = sample::build(self.today);
        self.data.profile = profile;
        self.data.count.phases = phases;
        self.data.team = team;
    }

    /// Wipes days, tasks, events, counts and employees. Keeps the store profile,
    /// count sections and shift-checklist duties.
    pub fn clear_all(&mut self) {
        let profile = std::mem::take(&mut self.data.profile);
        let phases = std::mem::take(&mut self.data.count.phases);
        let duties = std::mem::take(&mut self.data.team.duties);
        self.data = Data { profile, ..Default::default() };
        self.data.count.phases = phases;
        self.data.team.duties = duties;
    }

    pub fn set_profile(&mut self, json: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let device_id = std::mem::take(&mut self.data.profile.device_id);
        self.data.profile = Profile { device_id, ..Profile::from_value(&v) };
        Ok(())
    }

    pub fn ensure_device_id(&mut self, id: &str) -> bool {
        if self.data.profile.device_id.is_empty() {
            self.data.profile.device_id = clip(id, 80);
            return true;
        }
        false
    }

    // ------------------------------------------------------------ entries

    /// Returns true when an existing day was overwritten.
    pub fn upsert_entry(&mut self, date: &str, count: &str, status: &str, note: &str) -> Result<bool, String> {
        let date = Date::parse_iso(date).ok_or("Pick a valid date.")?;
        let count = parse_count(count).ok_or(format!("Enter a whole number of transactions (0 to {MAX_COUNT})."))?;
        let status = Status::parse(status).unwrap_or(Status::Normal);
        let entry = Entry { date, count, status, note: clip(note, NOTE_MAX), updated_at: Some(self.now.clone()) };
        self.go_live();
        let existed = self.data.entries.insert(date, entry).is_some();
        Ok(existed)
    }

    pub fn get_entry(&self, date: &str) -> Option<&Entry> {
        self.data.entries.get(&Date::parse_iso(date)?)
    }

    pub fn delete_entry(&mut self, date: &str) -> Option<Entry> {
        self.data.entries.remove(&Date::parse_iso(date)?)
    }

    pub fn restore_entry(&mut self, json: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let e = Entry::from_value(&v)?;
        self.data.entries.insert(e.date, e);
        Ok(())
    }

    pub fn apply_lines(&mut self, text: &str) -> ImportReport {
        let p = io::parse_lines(text, self.today);
        let report = report_of(&p);
        if !p.entries.is_empty() {
            self.go_live();
            for mut e in p.entries {
                e.updated_at = Some(self.now.clone());
                self.data.entries.insert(e.date, e);
            }
        }
        report
    }

    /// Merges a backup / CSV into the current data (matching dates and ids are replaced).
    pub fn import(&mut self, text: &str, file_name: &str) -> Result<ImportReport, String> {
        let p = io::parse_any(text, file_name, self.today, &self.now)?;
        let report = report_of(&p);
        if report.entries + report.events + report.todos + report.counts == 0 {
            let first = report.issues.first().map(|i| format!(" First problem (line {}): {}", i.line, i.reason));
            return Err(format!("Nothing to import.{}", first.unwrap_or_default()));
        }
        self.go_live();
        for e in p.entries {
            self.data.entries.insert(e.date, e);
        }
        for ev in p.events.unwrap_or_default() {
            upsert_by_id(&mut self.data.events, ev, |e| &e.id);
        }
        for t in p.todos.unwrap_or_default() {
            upsert_by_id(&mut self.data.todos, t, |t| &t.id);
        }
        if let Some(c) = p.count {
            self.data.count.merge_history(c.history);
        }
        if let Some(t) = p.team {
            self.data.team.merge(t);
        }
        if let Some(pr) = p.profile {
            let cur = &mut self.data.profile;
            if cur.store_name.is_empty() && cur.store_number.is_empty() {
                let device_id = std::mem::take(&mut cur.device_id);
                *cur = Profile { device_id, ..pr };
            }
        }
        Ok(report)
    }

    pub fn export_json(&self) -> String {
        self.data.to_json(&self.now, true)
    }

    pub fn export_csv(&self) -> String {
        io::export_csv(&self.data)
    }

    pub fn log_rows(&self, query: &str, status: &str, newest_first: bool) -> Vec<LogRow<'_>> {
        let q = query.trim().to_lowercase();
        let status = Status::parse(status);
        let mut rows: Vec<LogRow> = self
            .data
            .entries
            .values()
            .filter(|e| status.map_or(true, |s| e.status == s))
            .map(|e| LogRow {
                date: e.date,
                weekday: e.date.weekday_name(),
                count: e.count,
                status: e.status,
                note: &e.note,
                events: self.data.events_on(e.date).map(EventBrief::from).collect(),
            })
            .filter(|r| {
                if q.is_empty() {
                    return true;
                }
                let hay = format!(
                    "{} {} {} {} {} {}",
                    r.date,
                    r.weekday,
                    r.count,
                    r.status.label(),
                    r.note,
                    r.events.iter().map(|e| format!("{} {} {}", e.title, e.vendor, e.notes)).collect::<Vec<_>>().join(" ")
                )
                .to_lowercase();
                q.split_whitespace().all(|w| hay.contains(w))
            })
            .collect();
        if newest_first {
            rows.reverse();
        }
        rows
    }

    pub fn analytics(&self) -> analytics::Analytics {
        analytics::compute(&self.data, self.today)
    }

    // ------------------------------------------------------------ events

    pub fn events_for(&self, date: &str) -> Vec<EventBrief> {
        Date::parse_iso(date).map(|d| self.data.events_on(d).map(EventBrief::from).collect()).unwrap_or_default()
    }

    pub fn upsert_event(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let ev = RepeatEvent::from_value(&v, new_id)?;
        upsert_by_id(&mut self.data.events, ev, |e| &e.id);
        Ok(())
    }

    pub fn toggle_event(&mut self, id: &str) {
        if let Some(e) = self.data.events.iter_mut().find(|e| e.id == id) {
            e.active = !e.active;
        }
    }

    pub fn delete_event(&mut self, id: &str) {
        self.data.events.retain(|e| e.id != id);
    }

    // ------------------------------------------------------------ cigarette count

    pub fn count_view(&self) -> crate::count::CountView<'_> {
        self.data.count.view()
    }
    pub fn count_start(&mut self) {
        self.data.count.start(&self.now);
    }
    pub fn count_enter(&mut self, value: u32) -> Result<(), String> {
        self.data.count.enter(value)
    }
    pub fn count_back(&mut self) -> Result<(), String> {
        self.data.count.back()
    }
    /// Returns the finished record's id when the last section was completed.
    pub fn count_done_phase(&mut self, new_id: &str) -> Result<Option<String>, String> {
        let now = self.now.clone();
        Ok(self.data.count.done_phase(self.today, &now, new_id)?.map(|r| r.id))
    }
    pub fn count_discard(&mut self) {
        self.data.count.discard()
    }
    pub fn count_reopen(&mut self, id: &str) -> Result<(), String> {
        self.data.count.reopen(id)
    }
    pub fn count_delete(&mut self, id: &str) {
        self.data.count.delete_record(id)
    }
    pub fn count_set_phases(&mut self, json: &str) -> Result<(), String> {
        self.data.count.set_phases(json)
    }
    pub fn count_csv(&self, id: &str) -> Option<String> {
        self.data.count.csv(id)
    }

    // ------------------------------------------------------------ employees

    pub fn team_view(&self, day: &str) -> Result<crate::team::TeamView<'_>, String> {
        let d = if day.is_empty() { self.today } else { Date::parse_iso(day).ok_or("Pick a valid date.")? };
        Ok(self.data.team.view(d, self.today))
    }
    pub fn team_upsert_employee(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        self.data.team.upsert_employee(json, new_id)
    }
    pub fn team_remove_employee(&mut self, id: &str) {
        self.data.team.remove_employee(id)
    }
    pub fn team_upsert_reminder(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        self.data.team.upsert_reminder(json, new_id)
    }
    pub fn team_toggle_reminder(&mut self, id: &str) {
        let now = self.now.clone();
        self.data.team.toggle_reminder(id, &now)
    }
    pub fn team_delete_reminder(&mut self, id: &str) {
        self.data.team.delete_reminder(id)
    }
    pub fn team_clear_done_reminders(&mut self) -> usize {
        self.data.team.clear_done_reminders()
    }
    pub fn team_set_duties(&mut self, json: &str) -> Result<(), String> {
        self.data.team.set_duties(json)
    }
    pub fn team_check(&mut self, day: &str, duty_id: &str, by: &str) -> Result<(), String> {
        let d = Date::parse_iso(day).ok_or("Pick a valid date.")?;
        let now = self.now.clone();
        self.data.team.check(d, duty_id, by, &now, self.today)
    }
    pub fn team_uncheck(&mut self, day: &str, duty_id: &str) -> Result<(), String> {
        let d = Date::parse_iso(day).ok_or("Pick a valid date.")?;
        self.data.team.uncheck(d, duty_id);
        Ok(())
    }

    // ------------------------------------------------------------ to-dos

    pub fn upsert_todo(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let incoming = Todo::from_value(&v, new_id, &self.now)?;
        match self.data.todos.iter_mut().find(|t| t.id == incoming.id) {
            Some(t) => {
                t.title = incoming.title;
                t.due_date = incoming.due_date;
                t.priority = incoming.priority;
                t.tag = incoming.tag;
            }
            None => self.data.todos.insert(0, Todo { completed: false, completed_at: None, created_at: self.now.clone(), ..incoming }),
        }
        Ok(())
    }

    pub fn toggle_todo(&mut self, id: &str) {
        let now = self.now.clone();
        if let Some(t) = self.data.todos.iter_mut().find(|t| t.id == id) {
            t.completed = !t.completed;
            t.completed_at = t.completed.then_some(now);
        }
    }

    pub fn delete_todo(&mut self, id: &str) {
        self.data.todos.retain(|t| t.id != id);
    }

    pub fn clear_completed(&mut self) -> usize {
        let before = self.data.todos.len();
        self.data.todos.retain(|t| !t.completed);
        before - self.data.todos.len()
    }

    pub fn todos_view(&self, filter: &str, sort: &str) -> TodoView<'_> {
        let today = self.today;
        let due_state = |t: &Todo| match (t.completed, t.due_date) {
            (true, _) => "done",
            (false, None) => "none",
            (false, Some(d)) if d < today => "overdue",
            (false, Some(d)) if d == today => "today",
            _ => "upcoming",
        };
        let mut items: Vec<&Todo> = self
            .data
            .todos
            .iter()
            .filter(|t| match filter {
                "ACTIVE" => !t.completed,
                "COMPLETED" => t.completed,
                _ => true,
            })
            .collect();
        let far = Date::from_ymd(2100, 12, 31).unwrap();
        match sort {
            "DUE_ASC" => items.sort_by_key(|t| (t.completed, t.due_date.is_none(), t.due_date.unwrap_or(far))),
            "PRIORITY_DESC" => items.sort_by_key(|t| (t.completed, Reverse(t.priority), t.due_date.unwrap_or(far))),
            "NEWEST" => items.sort_by(|a, b| b.created_at.cmp(&a.created_at)),
            _ => items.sort_by_key(|t| {
                let rank = match due_state(t) {
                    "overdue" | "today" => 0,
                    "upcoming" => 1,
                    _ => 2,
                };
                (t.completed, rank, t.due_date.unwrap_or(far), Reverse(t.priority), Reverse(t.created_at.clone()))
            }),
        }
        let all = &self.data.todos;
        TodoView {
            active: all.iter().filter(|t| !t.completed).count(),
            completed: all.iter().filter(|t| t.completed).count(),
            due_now: all.iter().filter(|t| matches!(due_state(t), "overdue" | "today")).count(),
            items: items.into_iter().map(|t| TodoRow { todo: t, due_state: due_state(t) }).collect(),
        }
    }
}

fn report_of(p: &Parsed) -> ImportReport {
    ImportReport {
        format: p.format,
        entries: p.entries.len(),
        events: p.events.as_ref().map_or(0, Vec::len),
        todos: p.todos.as_ref().map_or(0, Vec::len),
        counts: p.count.as_ref().map_or(0, |c| c.history.len()),
        issues: p.issues.clone(),
    }
}

fn upsert_by_id<T>(list: &mut Vec<T>, item: T, id: impl Fn(&T) -> &String) {
    match list.iter().position(|x| id(x) == id(&item)) {
        Some(i) => list[i] = item,
        None => list.push(item),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        let mut a = App::default();
        a.set_clock("2026-12-01", "2026-12-01T12:00:00Z").unwrap();
        a
    }

    #[test]
    fn save_load_roundtrip() {
        let mut a = app();
        a.load_sample();
        a.ensure_device_id("dev_1");
        let saved = a.save();
        let mut b = app();
        b.load(&saved).unwrap();
        assert_eq!(a.data.entries, b.data.entries);
        assert_eq!(a.data.events, b.data.events);
        assert_eq!(a.data.todos, b.data.todos);
        assert_eq!(b.data.profile.device_id, "dev_1");
        assert!(b.data.is_sample);
    }

    #[test]
    fn entry_crud_marks_live() {
        let mut a = app();
        a.load_sample();
        a.ensure_device_id("dev_1");
        // First real count replaces the demo data (but keeps the device/profile).
        assert!(!a.upsert_entry("2026-11-30", "245", "Normal", "ok").unwrap());
        assert!(!a.data.is_sample);
        assert_eq!(a.data.entries.len(), 1);
        assert!(a.data.todos.is_empty());
        assert_eq!(a.data.profile.device_id, "dev_1");
        assert!(a.upsert_entry("2026-11-30", "246", "Normal", "ok").unwrap());
        assert!(a.upsert_entry("2026-11-30", "-3", "Normal", "").is_err());
        assert!(a.upsert_entry("2026-11-30", "12.5", "Normal", "").is_err());
        let removed = a.delete_entry("2026-11-30").unwrap();
        assert!(a.get_entry("2026-11-30").is_none());
        a.restore_entry(&serde_json::to_string(&removed).unwrap()).unwrap();
        assert_eq!(a.get_entry("2026-11-30").unwrap().count, 246);
    }

    #[test]
    fn import_replaces_sample_and_keeps_device() {
        let mut a = app();
        a.load_sample();
        a.ensure_device_id("dev_1");
        let r = a.import("2026-11-01, 150\n2026-11-02, 160, holiday", "x.csv").unwrap();
        assert_eq!(r.entries, 2);
        assert_eq!(a.data.entries.len(), 2);
        assert!(a.data.events.is_empty());
        assert_eq!(a.data.profile.device_id, "dev_1");
        assert!(a.import("garbage", "x.csv").is_err());
    }

    #[test]
    fn todo_sorting() {
        let mut a = app();
        a.load_sample();
        let v = a.todos_view("ALL", "SMART");
        assert_eq!(v.items[0].due_state, "overdue");
        assert_eq!(v.items.last().unwrap().due_state, "done");
        assert_eq!(v.due_now, 2);
        a.upsert_todo(r#"{"title":"New one","priority":"High"}"#, "todo_new").unwrap();
        assert_eq!(a.data.todos[0].id, "todo_new");
        a.toggle_todo("todo_new");
        assert!(a.data.todos[0].completed_at.is_some());
        assert_eq!(a.clear_completed(), 2);
    }

    #[test]
    fn count_survives_going_live_but_demo_counts_do_not() {
        let mut a = app();
        a.load_sample();
        assert_eq!(a.data.count.history.len(), 2);
        a.count_start();
        a.count_enter(50).unwrap();
        a.upsert_entry("2026-11-30", "200", "Normal", "").unwrap(); // first real count
        assert!(a.data.count.history.is_empty());
        assert_eq!(a.data.count.session.as_ref().unwrap().rows[0], vec![50]);
        // saved & reloaded intact
        let mut b = app();
        b.load(&a.save()).unwrap();
        assert_eq!(b.data.count, a.data.count);
        // Start fresh keeps edited sections
        b.count_set_phases(r#"[{"name":"Wall","unit":"packs","mult":1}]"#).unwrap();
        b.clear_all();
        assert_eq!(b.data.count.phases[0].name, "Wall");
        assert!(b.data.count.session.is_none());
    }

    #[test]
    fn employees_survive_demo_and_sync_roundtrip() {
        let mut a = app();
        a.load_sample();
        a.team_upsert_employee(r#"{"name":"Sam"}"#, "e1").unwrap();
        a.upsert_entry("2026-11-30", "200", "Normal", "").unwrap(); // goes live
        assert_eq!(a.data.team.employees.len(), 1);
        let mut b = app();
        b.load(&a.save()).unwrap();
        assert_eq!(b.data.team, a.data.team);
        b.clear_all();
        assert!(b.data.team.employees.is_empty());
        assert!(!b.data.team.duties.is_empty());
    }

    #[test]
    fn log_search() {
        let mut a = app();
        a.load_sample();
        assert!(!a.log_rows("heartland", "ALL", true).is_empty());
        assert!(a.log_rows("rainstorm", "ALL", true).len() == 1);
        assert!(a.log_rows("", "flagged", true).len() == 2);
    }
}
