//! Import (JSON backups, CSV files, pasted lines incl. Excel tab-separated) and CSV export.

use crate::date::{weekday_from_name, Date};
use crate::model::*;
use serde::Serialize;
use serde_json::Value;

#[derive(Serialize, Debug, Clone)]
pub struct Issue {
    pub line: usize,
    pub reason: String,
}

#[derive(Debug, Default)]
pub struct Parsed {
    pub format: &'static str,
    pub is_sample: Option<bool>,
    pub profile: Option<Profile>,
    pub entries: Vec<Entry>,
    pub events: Option<Vec<RepeatEvent>>,
    pub todos: Option<Vec<Todo>>,
    pub count: Option<crate::count::CigCount>,
    pub team: Option<crate::team::Team>,
    pub issues: Vec<Issue>,
}

pub fn parse_any(text: &str, file_name: &str, today: Date, now: &str) -> Result<Parsed, String> {
    let t = text.trim_start_matches('\u{feff}').trim();
    if t.is_empty() {
        return Err("The file is empty.".into());
    }
    if file_name.to_ascii_lowercase().ends_with(".json") || t.starts_with('{') || t.starts_with('[') {
        parse_json(t, now)
    } else {
        Ok(parse_lines(t, today))
    }
}

pub fn parse_json(text: &str, now: &str) -> Result<Parsed, String> {
    let v: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("Not a valid JSON backup ({e})."))?;
    let mut p = Parsed { format: "json", ..Default::default() };
    let (list, obj) = match &v {
        Value::Array(a) => (a.as_slice(), None),
        Value::Object(_) => (v.get("entries").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]), Some(&v)),
        _ => return Err("Expected a JSON object or array.".into()),
    };
    for (i, item) in list.iter().enumerate() {
        match Entry::from_value(item) {
            Ok(e) => p.entries.push(e),
            Err(reason) => p.issues.push(Issue { line: i + 1, reason: format!("entry #{}: {reason}", i + 1) }),
        }
    }
    if let Some(o) = obj {
        p.is_sample = o.get("isSampleData").and_then(Value::as_bool);
        p.profile = o.get("profile").filter(|x| x.is_object()).map(Profile::from_value);
        p.count = o.get("cigCount").filter(|x| x.is_object()).map(crate::count::CigCount::from_value);
        p.team = o.get("team").filter(|x| x.is_object()).map(crate::team::Team::from_value);
        if let Some(arr) = o.get("repeatableEvents").and_then(Value::as_array) {
            let mut evs = Vec::new();
            for (i, x) in arr.iter().enumerate() {
                match RepeatEvent::from_value(x, &format!("evt-import-{i}")) {
                    Ok(e) => evs.push(e),
                    Err(reason) => p.issues.push(Issue { line: i + 1, reason: format!("event #{}: {reason}", i + 1) }),
                }
            }
            p.events = Some(evs);
        }
        if let Some(arr) = o.get("todos").and_then(Value::as_array) {
            let mut tds = Vec::new();
            for (i, x) in arr.iter().enumerate() {
                match Todo::from_value(x, &format!("todo-import-{i}"), now) {
                    Ok(t) => tds.push(t),
                    Err(reason) => p.issues.push(Issue { line: i + 1, reason: format!("task #{}: {reason}", i + 1) }),
                }
            }
            p.todos = Some(tds);
        }
    }
    Ok(p)
}

/// One entry per line. Accepted shapes:
/// - `date, count[, status][, note…]`
/// - `date, weekday, count, status, note` (older export)
/// - `date, weekday, count, status, events, note` (this app's CSV export)
///
/// Dates may be `YYYY-MM-DD`, `M/D/YYYY` or `M/D`. Tabs (pasted from Excel) work too.
pub fn parse_lines(text: &str, today: Date) -> Parsed {
    let mut p = Parsed { format: "csv", ..Default::default() };
    let (year, _, _) = today.ymd();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.trim_start_matches('\u{feff}').trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let cells: Vec<String> = if line.contains('\t') {
            line.split('\t').map(|c| c.trim().to_string()).collect()
        } else {
            split_csv_line(line).into_iter().map(|c| c.trim().to_string()).collect()
        };
        if cells[0].eq_ignore_ascii_case("date") {
            continue;
        }
        match parse_row(&cells, year) {
            Ok(e) => p.entries.push(e),
            Err(reason) => p.issues.push(Issue { line: i + 1, reason }),
        }
    }
    p
}

fn parse_row(cells: &[String], default_year: i32) -> Result<Entry, String> {
    let date = Date::parse_flexible(&cells[0], default_year)
        .ok_or_else(|| format!("\"{}\" isn't a date (use YYYY-MM-DD or M/D)", cells[0]))?;
    if cells.len() < 2 || cells[1].is_empty() {
        return Err(format!("{date}: missing transaction count"));
    }
    let has_weekday_col = cells.len() >= 3
        && parse_count(&cells[1]).is_none()
        && weekday_from_name(&cells[1]).is_some()
        && parse_count(&cells[2]).is_some();
    let (count_idx, rest_idx, has_events_col) =
        if has_weekday_col { (2, 3, cells.len() >= 6) } else { (1, 2, false) };
    let count = parse_count(&cells[count_idx])
        .ok_or_else(|| format!("{date}: \"{}\" isn't a whole number from 0 to {MAX_COUNT}", cells[count_idx]))?;
    let rest: &[String] = cells.get(rest_idx..).unwrap_or(&[]);
    let (status, mut notes): (Status, Vec<&str>) = match rest.first().and_then(|s| Status::parse(s)) {
        Some(s) => (s, rest[1..].iter().map(String::as_str).collect()),
        None => (Status::Normal, rest.iter().map(String::as_str).collect()),
    };
    if has_events_col && !notes.is_empty() {
        notes.remove(0); // matched-events column is derived data, not a note
    }
    let note = notes.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ");
    Ok(Entry { date, count, status, note: clip(unescape_formula(&note), NOTE_MAX), updated_at: None })
}

pub fn split_csv_line(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' if in_quotes && chars.peek() == Some(&'"') => {
                cur.push('"');
                chars.next();
            }
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => out.push(std::mem::take(&mut cur)),
            _ => cur.push(ch),
        }
    }
    out.push(cur);
    out
}

/// Spreadsheet apps execute cells starting with = + - @ as formulas; neutralise on export.
fn csv_cell(s: &str) -> String {
    let guarded = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", guarded.replace('"', "\"\""))
}

fn unescape_formula(s: &str) -> &str {
    match s.strip_prefix('\'') {
        Some(rest) if rest.starts_with(['=', '+', '-', '@']) => rest,
        _ => s,
    }
}

pub fn export_csv(data: &Data) -> String {
    let mut lines = vec!["Date,Weekday,Completed_Transactions,Status,Matched_Events_And_Vendors,Day_Note".to_string()];
    for e in data.entries.values() {
        let events = data
            .events_on(e.date)
            .map(|ev| if ev.vendor.is_empty() { ev.title.clone() } else { format!("{} [{}]", ev.title, ev.vendor) })
            .collect::<Vec<_>>()
            .join("; ");
        lines.push(format!(
            "{},{},{},{},{},{}",
            e.date,
            e.date.weekday_name(),
            e.count,
            csv_cell(e.status.label()),
            csv_cell(&events),
            csv_cell(&e.note)
        ));
    }
    lines.join("\r\n") + "\r\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        Date::parse_iso("2026-12-01").unwrap()
    }

    #[test]
    fn bulk_paste_shapes() {
        let p = parse_lines(
            "2026-10-05, 198, Normal, Monday shift\n\
             10/6, 212\n\
             2026-10-07, 154, Weather / Event, Rainy day, roads closed\n\
             2026-10-08, 160, slow, quiet afternoon\n\
             2026-10-09\tFriday\t230\tNormal\tbusy\n\
             nonsense line\n\
             2026-10-10, abc",
            today(),
        );
        assert_eq!(p.entries.len(), 5);
        assert_eq!(p.issues.len(), 2);
        assert_eq!(p.entries[1].date.iso(), "2026-10-06");
        assert_eq!(p.entries[2].note, "Rainy day, roads closed");
        assert_eq!(p.entries[3].status, Status::Normal);
        assert_eq!(p.entries[3].note, "slow, quiet afternoon");
        assert_eq!(p.entries[4].count, 230);
    }

    #[test]
    fn csv_roundtrip() {
        let mut data = Data::default();
        let e = Entry {
            date: today(),
            count: 245,
            status: Status::Flagged,
            note: "=SUM(A1) said \"hi\", ok".into(),
            updated_at: None,
        };
        data.entries.insert(e.date, e.clone());
        let csv = export_csv(&data);
        let back = parse_lines(&csv, today());
        assert!(back.issues.is_empty(), "{:?}", back.issues);
        assert_eq!(back.entries[0].note, e.note);
        assert_eq!(back.entries[0].status, Status::Flagged);
        assert_eq!(back.entries[0].count, 245);
    }

    #[test]
    fn legacy_json_import() {
        let legacy = r#"{"isSampleData":false,"entries":[{"date":"2026-10-01","count":150,"status":"Normal","note":""},{"date":"bad","count":1}],
            "repeatableEvents":[{"id":"evt-1","title":"Delivery","vendor":"Heartland","mode":"weekly","weekdays":[5],"specificDate":"","startDate":"2026-10-01","notes":"","active":true}],
            "todos":[{"id":"t1","title":"Call vendor","dueDate":"","priority":"High","tag":"Vendor","completed":false,"createdAt":"2026-11-01T00:00:00Z"}]}"#;
        let p = parse_json(legacy, "now").unwrap();
        assert_eq!(p.entries.len(), 1);
        assert_eq!(p.issues.len(), 1);
        assert_eq!(p.events.unwrap()[0].vendor, "Heartland");
        assert_eq!(p.todos.unwrap()[0].priority, Priority::High);
    }
}
