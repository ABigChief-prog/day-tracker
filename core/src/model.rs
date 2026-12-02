//! Data model. Everything coming from storage, imports or the UI goes through
//! the lenient `from_value` constructors so bad data is cleaned or rejected
//! with a readable reason instead of crashing the app.

use crate::date::Date;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

pub const SCHEMA_VERSION: u32 = 2;
pub const NOTE_MAX: usize = 240;
pub const MAX_COUNT: u32 = 1_000_000;
pub const TODO_TAGS: [&str; 5] = ["General", "Staffing", "Vendor", "Inventory", "Admin"];

/// Trim, drop control characters, cap length (in characters, not bytes).
pub fn clip(s: &str, max: usize) -> String {
    s.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

pub fn str_field(v: &Value, key: &str) -> String {
    match v.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

fn opt_date_field(v: &Value, key: &str) -> Option<Date> {
    Date::parse_iso(&str_field(v, key))
}

/// Whole, non-negative transaction count. Allows "1,245".
pub fn parse_count(s: &str) -> Option<u32> {
    let c: String = s.trim().chars().filter(|ch| *ch != ',' && *ch != '_').collect();
    if c.is_empty() || c.len() > 9 || !c.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n: u32 = c.parse().ok()?;
    (n <= MAX_COUNT).then_some(n)
}

fn count_from_value(v: Option<&Value>) -> Option<u32> {
    match v? {
        Value::Number(n) => {
            let f = n.as_f64()?;
            (f.is_finite() && f >= 0.0 && f <= MAX_COUNT as f64).then(|| f.floor() as u32)
        }
        Value::String(s) => parse_count(s),
        _ => None,
    }
}

// ---------------------------------------------------------------- Status

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Status {
    #[serde(rename = "Normal")]
    Normal,
    #[serde(rename = "Weather / Event")]
    Weather,
    #[serde(rename = "Holiday / Payday")]
    Holiday,
    #[serde(rename = "Flagged / Incomplete Closeout")]
    Flagged,
}

impl Status {
    pub const ALL: [Status; 4] = [Status::Normal, Status::Weather, Status::Holiday, Status::Flagged];

    pub fn label(self) -> &'static str {
        match self {
            Status::Normal => "Normal",
            Status::Weather => "Weather / Event",
            Status::Holiday => "Holiday / Payday",
            Status::Flagged => "Flagged / Incomplete Closeout",
        }
    }

    /// Full labels or short keywords ("weather", "holiday", "flagged", "w", ...).
    pub fn parse(s: &str) -> Option<Status> {
        let k = s.trim().to_ascii_lowercase();
        if let Some(st) = Self::ALL.iter().find(|st| st.label().to_ascii_lowercase() == k) {
            return Some(*st);
        }
        match k.as_str() {
            "normal" | "n" | "ok" | "clean" => Some(Status::Normal),
            "weather" | "event" | "w" | "weather/event" => Some(Status::Weather),
            "holiday" | "payday" | "h" | "holiday/payday" => Some(Status::Holiday),
            "flagged" | "flag" | "incomplete" | "f" => Some(Status::Flagged),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------- Entry

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub date: Date,
    pub count: u32,
    pub status: Status,
    pub note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

impl Entry {
    pub fn from_value(v: &Value) -> Result<Entry, String> {
        let raw_date = str_field(v, "date");
        let date = Date::parse_iso(&raw_date).ok_or_else(|| format!("invalid date \"{raw_date}\""))?;
        let count = count_from_value(v.get("count")).ok_or_else(|| format!("{raw_date}: invalid transaction count"))?;
        Ok(Entry {
            date,
            count,
            // Unknown statuses fall back to Normal (matches the original app).
            status: Status::parse(&str_field(v, "status")).unwrap_or(Status::Normal),
            note: clip(&str_field(v, "note"), NOTE_MAX),
            updated_at: Some(clip(&str_field(v, "updatedAt"), 40)).filter(|s| !s.is_empty()),
        })
    }
}

// ---------------------------------------------------------------- Repeating events

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum EventMode {
    Weekly,
    Oneoff,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RepeatEvent {
    pub id: String,
    pub title: String,
    pub vendor: String,
    pub mode: EventMode,
    pub weekdays: Vec<u8>,
    pub specific_date: Option<Date>,
    pub start_date: Option<Date>,
    pub notes: String,
    pub active: bool,
}

impl RepeatEvent {
    pub fn from_value(v: &Value, fallback_id: &str) -> Result<RepeatEvent, String> {
        let title = clip(&str_field(v, "title"), 120);
        if title.is_empty() {
            return Err("event needs a title".into());
        }
        let mode = if str_field(v, "mode") == "oneoff" { EventMode::Oneoff } else { EventMode::Weekly };
        let mut weekdays: Vec<u8> = v
            .get("weekdays")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.parse().ok())))
                    .filter(|n| *n <= 6)
                    .map(|n| n as u8)
                    .collect()
            })
            .unwrap_or_default();
        weekdays.sort_unstable();
        weekdays.dedup();
        let specific_date = opt_date_field(v, "specificDate");
        if mode == EventMode::Weekly && weekdays.is_empty() {
            return Err(format!("\"{title}\": pick at least one weekday"));
        }
        if mode == EventMode::Oneoff && specific_date.is_none() {
            return Err(format!("\"{title}\": pick a date for the one-off reminder"));
        }
        let id = clip(&str_field(v, "id"), 80);
        Ok(RepeatEvent {
            id: if id.is_empty() { fallback_id.to_string() } else { id },
            title,
            vendor: clip(&str_field(v, "vendor"), 100),
            mode,
            weekdays: if mode == EventMode::Weekly { weekdays } else { vec![] },
            specific_date: if mode == EventMode::Oneoff { specific_date } else { None },
            start_date: if mode == EventMode::Weekly { opt_date_field(v, "startDate") } else { None },
            notes: clip(&str_field(v, "notes"), 200),
            active: v.get("active").and_then(Value::as_bool).unwrap_or(true),
        })
    }

    pub fn matches(&self, d: Date) -> bool {
        if !self.active {
            return false;
        }
        match self.mode {
            EventMode::Oneoff => self.specific_date == Some(d),
            EventMode::Weekly => {
                self.weekdays.contains(&d.weekday()) && self.start_date.map_or(true, |s| d >= s)
            }
        }
    }
}

// ---------------------------------------------------------------- To-dos

#[derive(Serialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Priority {
    Low,
    Normal,
    High,
}

impl Priority {
    pub fn parse(s: &str) -> Priority {
        match s.trim().to_ascii_lowercase().as_str() {
            "low" => Priority::Low,
            "high" => Priority::High,
            _ => Priority::Normal,
        }
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Todo {
    pub id: String,
    pub title: String,
    pub due_date: Option<Date>,
    pub priority: Priority,
    pub tag: String,
    pub completed: bool,
    pub created_at: String,
    pub completed_at: Option<String>,
}

pub fn normalize_tag(s: &str) -> String {
    TODO_TAGS
        .iter()
        .find(|t| t.eq_ignore_ascii_case(s.trim()))
        .unwrap_or(&"General")
        .to_string()
}

impl Todo {
    pub fn from_value(v: &Value, fallback_id: &str, now: &str) -> Result<Todo, String> {
        let title = clip(&str_field(v, "title"), 160);
        if title.is_empty() {
            return Err("task needs a title".into());
        }
        let id = clip(&str_field(v, "id"), 80);
        let created = clip(&str_field(v, "createdAt"), 40);
        let completed = v.get("completed").and_then(Value::as_bool).unwrap_or(false);
        Ok(Todo {
            id: if id.is_empty() { fallback_id.to_string() } else { id },
            title,
            due_date: opt_date_field(v, "dueDate"),
            priority: Priority::parse(&str_field(v, "priority")),
            tag: normalize_tag(&str_field(v, "tag")),
            completed,
            created_at: if created.is_empty() { now.to_string() } else { created },
            completed_at: Some(clip(&str_field(v, "completedAt"), 40)).filter(|s| completed && !s.is_empty()),
        })
    }
}

// ---------------------------------------------------------------- Store profile

/// Who/where this log belongs to. `device_id` is stable per phone so data can be
/// merged per store later (regional manager view).
#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Profile {
    pub store_name: String,
    pub store_number: String,
    pub manager_name: String,
    pub region: String,
    pub device_id: String,
}

impl Profile {
    pub fn from_value(v: &Value) -> Profile {
        Profile {
            store_name: clip(&str_field(v, "storeName"), 80),
            store_number: clip(&str_field(v, "storeNumber"), 30),
            manager_name: clip(&str_field(v, "managerName"), 80),
            region: clip(&str_field(v, "region"), 80),
            device_id: clip(&str_field(v, "deviceId"), 80),
        }
    }
}

// ---------------------------------------------------------------- Whole dataset

#[derive(Clone, Debug, Default)]
pub struct Data {
    pub is_sample: bool,
    pub profile: Profile,
    pub entries: BTreeMap<Date, Entry>,
    pub events: Vec<RepeatEvent>,
    pub todos: Vec<Todo>,
    pub count: crate::count::CigCount,
    pub team: crate::team::Team,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WireOut<'a> {
    app: &'static str,
    schema: u32,
    exported_at: &'a str,
    is_sample_data: bool,
    profile: &'a Profile,
    entries: Vec<&'a Entry>,
    repeatable_events: &'a [RepeatEvent],
    todos: &'a [Todo],
    cig_count: &'a crate::count::CigCount,
    team: &'a crate::team::Team,
}

impl Data {
    pub fn events_on(&self, d: Date) -> impl Iterator<Item = &RepeatEvent> {
        self.events.iter().filter(move |e| e.matches(d))
    }

    /// Storage + backup format. Also readable by the original HTML app's importer.
    pub fn to_json(&self, exported_at: &str, pretty: bool) -> String {
        let w = WireOut {
            app: "store-day-tracker",
            schema: SCHEMA_VERSION,
            exported_at,
            is_sample_data: self.is_sample,
            profile: &self.profile,
            entries: self.entries.values().collect(),
            repeatable_events: &self.events,
            todos: &self.todos,
            cig_count: &self.count,
            team: &self.team,
        };
        let r = if pretty { serde_json::to_string_pretty(&w) } else { serde_json::to_string(&w) };
        r.expect("serializing plain data cannot fail")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn entry_validation() {
        let e = Entry::from_value(&json!({"date":"2026-10-05","count":198.7,"status":"weather","note":"  rain\u{7} "})).unwrap();
        assert_eq!(e.count, 198);
        assert_eq!(e.status, Status::Weather);
        assert_eq!(e.note, "rain");
        assert!(Entry::from_value(&json!({"date":"2026-10-05","count":-1})).is_err());
        assert!(Entry::from_value(&json!({"date":"10/05/2026","count":1})).is_err());
        let e = Entry::from_value(&json!({"date":"2026-10-05","count":"1,245","status":"???"})).unwrap();
        assert_eq!((e.count, e.status), (1245, Status::Normal));
    }

    #[test]
    fn event_rules() {
        let ev = RepeatEvent::from_value(&json!({"title":"Delivery","mode":"weekly","weekdays":[5,5,9],"startDate":"2026-10-01"}), "x").unwrap();
        assert_eq!(ev.weekdays, vec![5]);
        assert!(ev.matches(Date::parse_iso("2026-10-02").unwrap())); // Friday
        assert!(!ev.matches(Date::parse_iso("2026-09-25").unwrap())); // before start
        assert!(RepeatEvent::from_value(&json!({"title":"x","mode":"weekly","weekdays":[]}), "x").is_err());
        assert!(RepeatEvent::from_value(&json!({"title":"x","mode":"oneoff","specificDate":""}), "x").is_err());
    }

    #[test]
    fn note_clip_is_char_safe() {
        let long = "é".repeat(500);
        assert_eq!(clip(&long, NOTE_MAX).chars().count(), NOTE_MAX);
    }
}
