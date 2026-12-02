//! Employees: basic info, dated reminders, and a daily shift checklist (who did each duty).
//! Store-only data: it is saved in the store's backups/sync copy but never shown to the DM.

use crate::date::Date;
use crate::model::{clip, str_field};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeMap;

pub const MAX_EMPLOYEES: usize = 200;
pub const MAX_DUTIES: usize = 40;
pub const MAX_REMINDERS: usize = 500;
/// Checklist history kept on the phone.
pub const CHECK_HISTORY_DAYS: i32 = 90;

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Shift {
    Opening,
    Anytime,
    Closing,
}

impl Shift {
    fn parse(s: &str) -> Shift {
        match s.trim().to_ascii_lowercase().as_str() {
            "opening" | "open" => Shift::Opening,
            "closing" | "close" => Shift::Closing,
            _ => Shift::Anytime,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Employee {
    pub id: String,
    pub name: String,
    pub role: String,
    pub phone: String,
    pub start_date: Option<Date>,
    pub notes: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub id: String,
    pub employee_id: String,
    pub title: String,
    pub due: Date,
    pub done: bool,
    pub done_at: Option<String>,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Duty {
    pub id: String,
    pub title: String,
    pub shift: Shift,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub duty_id: String,
    /// Employee id, or "" for "the manager".
    pub by: String,
    pub at: String,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Team {
    pub employees: Vec<Employee>,
    pub reminders: Vec<Reminder>,
    pub duties: Vec<Duty>,
    pub checks: BTreeMap<Date, Vec<Check>>,
}

pub fn default_duties() -> Vec<Duty> {
    let d = |id: &str, title: &str, shift| Duty { id: id.into(), title: title.into(), shift };
    vec![
        d("duty-open-registers", "Registers counted in", Shift::Opening),
        d("duty-open-cage", "Cig cage checked", Shift::Opening),
        d("duty-close-cigcount", "Cig count done", Shift::Closing),
        d("duty-close-registers", "Registers closed out", Shift::Closing),
        d("duty-close-cage", "Cig cage locked", Shift::Closing),
        d("duty-close-doors", "Doors & alarm set", Shift::Closing),
    ]
}

impl Default for Team {
    fn default() -> Self {
        Team { employees: vec![], reminders: vec![], duties: default_duties(), checks: BTreeMap::new() }
    }
}

fn id_of(v: &Value, fallback: &str) -> String {
    let id = clip(&str_field(v, "id"), 80);
    if id.is_empty() {
        fallback.to_string()
    } else {
        id
    }
}

fn employee_from(v: &Value, fallback: &str) -> Result<Employee, String> {
    let name = clip(&str_field(v, "name"), 60);
    if name.is_empty() {
        return Err("Enter the employee's name.".into());
    }
    Ok(Employee {
        id: id_of(v, fallback),
        name,
        role: clip(&str_field(v, "role"), 40),
        phone: clip(&str_field(v, "phone"), 30),
        start_date: Date::parse_iso(&str_field(v, "startDate")),
        notes: clip(&str_field(v, "notes"), 300),
    })
}

fn reminder_from(v: &Value, fallback: &str) -> Result<Reminder, String> {
    let title = clip(&str_field(v, "title"), 120);
    if title.is_empty() {
        return Err("Enter what the reminder is for.".into());
    }
    let due = Date::parse_iso(&str_field(v, "due")).ok_or("Pick a due date.")?;
    let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
    Ok(Reminder {
        id: id_of(v, fallback),
        employee_id: clip(&str_field(v, "employeeId"), 80),
        title,
        due,
        done,
        done_at: Some(clip(&str_field(v, "doneAt"), 40)).filter(|s| done && !s.is_empty()),
    })
}

fn duty_from(v: &Value, fallback: &str) -> Result<Duty, String> {
    let title = clip(&str_field(v, "title"), 80);
    if title.is_empty() {
        return Err("Every duty needs a name.".into());
    }
    Ok(Duty { id: id_of(v, fallback), title, shift: Shift::parse(&str_field(v, "shift")) })
}

impl Team {
    /// Lenient load from storage/backup JSON.
    pub fn from_value(v: &Value) -> Team {
        let arr = |k: &str| v.get(k).and_then(Value::as_array).cloned().unwrap_or_default();
        let employees = arr("employees").iter().enumerate().filter_map(|(i, x)| employee_from(x, &format!("emp-{i}")).ok()).take(MAX_EMPLOYEES).collect();
        let reminders = arr("reminders").iter().enumerate().filter_map(|(i, x)| reminder_from(x, &format!("rem-{i}")).ok()).take(MAX_REMINDERS).collect();
        let duties: Vec<Duty> = arr("duties").iter().enumerate().filter_map(|(i, x)| duty_from(x, &format!("duty-{i}")).ok()).take(MAX_DUTIES).collect();
        let mut checks = BTreeMap::new();
        if let Some(obj) = v.get("checks").and_then(Value::as_object) {
            for (k, list) in obj {
                let Some(d) = Date::parse_iso(k) else { continue };
                let items: Vec<Check> = list
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|c| {
                                let duty_id = clip(&str_field(c, "dutyId"), 80);
                                (!duty_id.is_empty()).then(|| Check { duty_id, by: clip(&str_field(c, "by"), 80), at: clip(&str_field(c, "at"), 40) })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    checks.insert(d, items);
                }
            }
        }
        Team { employees, reminders, duties: if duties.is_empty() { default_duties() } else { duties }, checks }
    }

    /// Merge a backup into this team (matching ids are replaced).
    pub fn merge(&mut self, other: Team) {
        for e in other.employees {
            match self.employees.iter().position(|x| x.id == e.id) {
                Some(i) => self.employees[i] = e,
                None => self.employees.push(e),
            }
        }
        for r in other.reminders {
            match self.reminders.iter().position(|x| x.id == r.id) {
                Some(i) => self.reminders[i] = r,
                None => self.reminders.push(r),
            }
        }
        for (d, list) in other.checks {
            let day = self.checks.entry(d).or_default();
            for c in list {
                day.retain(|x| x.duty_id != c.duty_id);
                day.push(c);
            }
        }
    }

    // ------------------------------------------------------------ employees

    pub fn upsert_employee(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let e = employee_from(&v, new_id)?;
        match self.employees.iter().position(|x| x.id == e.id) {
            Some(i) => self.employees[i] = e,
            None => {
                if self.employees.len() >= MAX_EMPLOYEES {
                    return Err(format!("Up to {MAX_EMPLOYEES} employees."));
                }
                self.employees.push(e);
            }
        }
        Ok(())
    }

    /// Removes the employee and their open reminders. Past checklist entries keep their id
    /// and show as "Former employee".
    pub fn remove_employee(&mut self, id: &str) {
        self.employees.retain(|e| e.id != id);
        self.reminders.retain(|r| !(r.employee_id == id && !r.done));
    }

    // ------------------------------------------------------------ reminders

    pub fn upsert_reminder(&mut self, json: &str, new_id: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let r = reminder_from(&v, new_id)?;
        match self.reminders.iter().position(|x| x.id == r.id) {
            Some(i) => {
                let keep = &self.reminders[i];
                self.reminders[i] = Reminder { done: keep.done, done_at: keep.done_at.clone(), ..r };
            }
            None => {
                if self.reminders.len() >= MAX_REMINDERS {
                    return Err("Too many reminders. Clear some finished ones first.".into());
                }
                self.reminders.push(Reminder { done: false, done_at: None, ..r });
            }
        }
        Ok(())
    }

    pub fn toggle_reminder(&mut self, id: &str, now: &str) {
        if let Some(r) = self.reminders.iter_mut().find(|r| r.id == id) {
            r.done = !r.done;
            r.done_at = r.done.then(|| now.to_string());
        }
    }

    pub fn delete_reminder(&mut self, id: &str) {
        self.reminders.retain(|r| r.id != id);
    }

    pub fn clear_done_reminders(&mut self) -> usize {
        let before = self.reminders.len();
        self.reminders.retain(|r| !r.done);
        before - self.reminders.len()
    }

    // ------------------------------------------------------------ checklist

    pub fn set_duties(&mut self, json: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let list = v.as_array().ok_or("Expected a list of duties.")?;
        if list.len() > MAX_DUTIES {
            return Err(format!("Up to {MAX_DUTIES} duties."));
        }
        let mut duties = Vec::with_capacity(list.len());
        for (i, d) in list.iter().enumerate() {
            duties.push(duty_from(d, &format!("duty-{}-{i}", list.len()))?);
        }
        self.duties = duties;
        Ok(())
    }

    /// Mark a duty done for a day by an employee (or "" for the manager). Re-checking replaces.
    pub fn check(&mut self, day: Date, duty_id: &str, by: &str, now: &str, today: Date) -> Result<(), String> {
        if !self.duties.iter().any(|d| d.id == duty_id) {
            return Err("That duty no longer exists.".into());
        }
        if day > today {
            return Err("You can't check off a future day.".into());
        }
        let list = self.checks.entry(day).or_default();
        list.retain(|c| c.duty_id != duty_id);
        list.push(Check { duty_id: duty_id.to_string(), by: by.to_string(), at: now.to_string() });
        let cutoff = today.add_days(-CHECK_HISTORY_DAYS);
        self.checks.retain(|d, l| *d >= cutoff && !l.is_empty());
        Ok(())
    }

    pub fn uncheck(&mut self, day: Date, duty_id: &str) {
        if let Some(l) = self.checks.get_mut(&day) {
            l.retain(|c| c.duty_id != duty_id);
            if l.is_empty() {
                self.checks.remove(&day);
            }
        }
    }

    // ------------------------------------------------------------ view

    fn name_of(&self, id: &str) -> String {
        if id.is_empty() {
            return "Manager".into();
        }
        self.employees.iter().find(|e| e.id == id).map(|e| e.name.clone()).unwrap_or_else(|| "Former employee".into())
    }

    pub fn view(&self, day: Date, today: Date) -> TeamView<'_> {
        let mut employees: Vec<&Employee> = self.employees.iter().collect();
        employees.sort_by_key(|e| e.name.to_lowercase());
        let day_checks = self.checks.get(&day);
        let mut checklist: Vec<ChecklistRow> = self
            .duties
            .iter()
            .map(|d| {
                let c = day_checks.and_then(|l| l.iter().find(|c| c.duty_id == d.id));
                ChecklistRow {
                    duty: d,
                    done_by: c.map(|c| c.by.as_str()),
                    done_by_name: c.map(|c| self.name_of(&c.by)),
                    done_at: c.map(|c| c.at.as_str()),
                }
            })
            .collect();
        checklist.sort_by_key(|r| r.duty.shift); // stable: keeps order within a shift
        let state = |r: &Reminder| match (r.done, r.due) {
            (true, _) => "done",
            (false, d) if d < today => "overdue",
            (false, d) if d == today => "today",
            _ => "upcoming",
        };
        let mut reminders: Vec<ReminderRow> = self
            .reminders
            .iter()
            .map(|r| ReminderRow { reminder: r, employee_name: if r.employee_id.is_empty() { String::new() } else { self.name_of(&r.employee_id) }, state: state(r) })
            .collect();
        reminders.sort_by_key(|r| (r.reminder.done, r.reminder.due));
        TeamView {
            day,
            done_count: checklist.iter().filter(|r| r.done_by.is_some()).count(),
            duty_count: checklist.len(),
            due_now: reminders.iter().filter(|r| matches!(r.state, "overdue" | "today")).count(),
            employees,
            checklist,
            reminders,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChecklistRow<'a> {
    pub duty: &'a Duty,
    pub done_by: Option<&'a str>,
    pub done_by_name: Option<String>,
    pub done_at: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderRow<'a> {
    #[serde(flatten)]
    pub reminder: &'a Reminder,
    pub employee_name: String,
    /// "overdue" | "today" | "upcoming" | "done"
    pub state: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamView<'a> {
    pub day: Date,
    pub employees: Vec<&'a Employee>,
    pub checklist: Vec<ChecklistRow<'a>>,
    pub done_count: usize,
    pub duty_count: usize,
    pub reminders: Vec<ReminderRow<'a>>,
    pub due_now: usize,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Date {
        Date::parse_iso(s).unwrap()
    }

    #[test]
    fn employees_reminders_checklist() {
        let mut t = Team::default();
        t.upsert_employee(r#"{"name":"Sam","role":"Clerk","startDate":"2026-06-01"}"#, "e1").unwrap();
        t.upsert_employee(r#"{"name":"Alex"}"#, "e2").unwrap();
        assert!(t.upsert_employee(r#"{"name":"  "}"#, "e3").is_err());
        t.upsert_reminder(r#"{"employeeId":"e1","title":"90-day review","due":"2026-11-30"}"#, "r1").unwrap();
        t.upsert_reminder(r#"{"employeeId":"e2","title":"Food handler cert","due":"2026-12-20"}"#, "r2").unwrap();
        let today = d("2026-12-02");
        t.check(today, "duty-close-cigcount", "e1", "now", today).unwrap();
        assert!(t.check(today, "nope", "e1", "now", today).is_err());
        assert!(t.check(d("2026-12-05"), "duty-close-cigcount", "e1", "now", today).is_err());
        let v = t.view(today, today);
        assert_eq!(v.employees[0].name, "Alex"); // sorted
        assert_eq!(v.done_count, 1);
        assert_eq!(v.checklist[0].duty.shift, Shift::Opening);
        let cig = v.checklist.iter().find(|r| r.duty.id == "duty-close-cigcount").unwrap();
        assert_eq!(cig.done_by_name.as_deref(), Some("Sam"));
        assert_eq!(v.reminders[0].state, "overdue");
        assert_eq!(v.due_now, 1);
        // removing Sam drops his open reminder; his past check shows "Former employee"
        t.remove_employee("e1");
        let v = t.view(today, today);
        assert_eq!(v.reminders.len(), 1);
        let cig = v.checklist.iter().find(|r| r.duty.id == "duty-close-cigcount").unwrap();
        assert_eq!(cig.done_by_name.as_deref(), Some("Former employee"));
    }

    #[test]
    fn roundtrip_and_history_pruning() {
        let mut t = Team::default();
        let today = d("2026-12-02");
        t.check(today.add_days(-200), "duty-open-cage", "", "x", today.add_days(-200)).unwrap();
        t.check(today, "duty-open-cage", "", "y", today).unwrap();
        assert_eq!(t.checks.len(), 1); // 200-day-old entry pruned
        t.set_duties(r#"[{"id":"a","title":"Mop","shift":"closing"},{"title":"Coffee","shift":"open"}]"#).unwrap();
        assert_eq!(t.duties[1].shift, Shift::Opening);
        let json = serde_json::to_value(&t).unwrap();
        assert_eq!(Team::from_value(&json), t);
    }
}
