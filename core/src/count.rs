//! Cigarette (or any) inventory count: walk through phases (racks, cage, loose, display),
//! one number per row, unlimited rows. Rebuilt from the standalone "Cig Count" app.
//!
//! Differences from the original:
//! - finished counts are kept in a history with the change vs. the previous count;
//! - phases are editable in the app and snapshotted per count, so editing them mid-count is safe;
//! - going Back to fix a row and then tapping Done no longer drops the rows after it.

use crate::date::Date;
use crate::model::{clip, str_field};
use serde::Serialize;
use serde_json::Value;

pub const MAX_VALUE: u32 = 99_999;
pub const MAX_PHASES: usize = 12;
pub const MAX_ROWS: usize = 500;
pub const MAX_HISTORY: usize = 120;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Phase {
    pub name: String,
    /// What is typed per row, e.g. "packs" or "cartons".
    pub unit: String,
    /// Packs per entered unit (cartons = 10).
    pub mult: u32,
}

impl Phase {
    fn new(name: &str, unit: &str, mult: u32) -> Phase {
        Phase { name: name.into(), unit: unit.into(), mult }
    }

    fn from_value(v: &Value) -> Result<Phase, String> {
        let name = clip(&str_field(v, "name"), 40);
        if name.is_empty() {
            return Err("Every section needs a name.".into());
        }
        let unit = clip(&str_field(v, "unit"), 20);
        let mult = v.get("mult").and_then(|m| m.as_u64().or_else(|| m.as_str().and_then(|s| s.trim().parse().ok()))).unwrap_or(1);
        if !(1..=1000).contains(&mult) {
            return Err(format!("\"{name}\": packs per unit must be 1 to 1000."));
        }
        Ok(Phase { name, unit: if unit.is_empty() { "packs".into() } else { unit }, mult: mult as u32 })
    }
}

pub fn default_phases() -> Vec<Phase> {
    vec![
        Phase::new("Main Racks", "packs", 1),
        Phase::new("Cage Cartons", "cartons", 10),
        Phase::new("Loose Packs", "packs", 1),
        Phase::new("Display", "packs", 1),
    ]
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub started_at: String,
    pub phases: Vec<Phase>,
    pub rows: Vec<Vec<u32>>,
    pub phase: usize,
    pub idx: usize,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    pub date: Date,
    pub finished_at: String,
    pub phases: Vec<Phase>,
    pub rows: Vec<Vec<u32>>,
}

impl Record {
    pub fn total_packs(&self) -> u64 {
        self.phases.iter().zip(&self.rows).map(|(p, r)| r.iter().map(|&v| v as u64).sum::<u64>() * p.mult as u64).sum()
    }
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CigCount {
    pub phases: Vec<Phase>,
    pub session: Option<Session>,
    pub history: Vec<Record>,
}

impl Default for CigCount {
    fn default() -> Self {
        CigCount { phases: default_phases(), session: None, history: vec![] }
    }
}

fn rows_from_value(v: Option<&Value>, n: usize) -> Vec<Vec<u32>> {
    let mut rows: Vec<Vec<u32>> = v
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .take(n)
                .map(|r| {
                    r.as_array()
                        .map(|xs| xs.iter().take(MAX_ROWS).map(|x| x.as_u64().unwrap_or(0).min(MAX_VALUE as u64) as u32).collect())
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    rows.resize(n, vec![]);
    rows
}

fn phases_from_value(v: Option<&Value>) -> Option<Vec<Phase>> {
    let ps: Vec<Phase> = v?.as_array()?.iter().filter_map(|p| Phase::from_value(p).ok()).take(MAX_PHASES).collect();
    (!ps.is_empty()).then_some(ps)
}

impl CigCount {
    /// Lenient load from storage/backup JSON.
    pub fn from_value(v: &Value) -> CigCount {
        let phases = phases_from_value(v.get("phases")).unwrap_or_else(default_phases);
        let session = v.get("session").filter(|s| s.is_object()).and_then(|s| {
            let phases = phases_from_value(s.get("phases"))?;
            let rows = rows_from_value(s.get("rows"), phases.len());
            let phase = (s.get("phase")?.as_u64()? as usize).min(phases.len() - 1);
            let idx = (s.get("idx")?.as_u64()? as usize).min(rows[phase].len());
            Some(Session { started_at: clip(&str_field(s, "startedAt"), 40), phases, rows, phase, idx })
        });
        let history = v
            .get("history")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Self::record_from_value).take(MAX_HISTORY).collect())
            .unwrap_or_default();
        CigCount { phases, session, history }
    }

    fn record_from_value(v: &Value) -> Option<Record> {
        let phases = phases_from_value(v.get("phases"))?;
        let id = clip(&str_field(v, "id"), 80);
        if id.is_empty() {
            return None;
        }
        Some(Record {
            id,
            date: Date::parse_iso(&str_field(v, "date"))?,
            finished_at: clip(&str_field(v, "finishedAt"), 40),
            rows: rows_from_value(v.get("rows"), phases.len()),
            phases,
        })
    }

    pub fn merge_history(&mut self, records: Vec<Record>) {
        for r in records {
            match self.history.iter().position(|h| h.id == r.id) {
                Some(i) => self.history[i] = r,
                None => self.history.push(r),
            }
        }
        self.history.sort_by(|a, b| b.finished_at.cmp(&a.finished_at));
        self.history.truncate(MAX_HISTORY);
    }

    pub fn set_phases(&mut self, json: &str) -> Result<(), String> {
        let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
        let list = v.as_array().ok_or("Expected a list of sections.")?;
        if list.is_empty() {
            return Err("Keep at least one section.".into());
        }
        if list.len() > MAX_PHASES {
            return Err(format!("Up to {MAX_PHASES} sections."));
        }
        self.phases = list.iter().map(Phase::from_value).collect::<Result<_, _>>()?;
        Ok(())
    }

    // ---------------------------------------------------------- counting

    pub fn start(&mut self, now: &str) {
        if self.session.is_none() {
            self.session = Some(Session {
                started_at: now.to_string(),
                phases: self.phases.clone(),
                rows: vec![vec![]; self.phases.len()],
                phase: 0,
                idx: 0,
            });
        }
    }

    fn session(&mut self) -> Result<&mut Session, String> {
        self.session.as_mut().ok_or_else(|| "No count in progress.".to_string())
    }

    /// Save a value at the cursor and move to the next row.
    pub fn enter(&mut self, value: u32) -> Result<(), String> {
        if value > MAX_VALUE {
            return Err(format!("Max {MAX_VALUE} per row."));
        }
        let s = self.session()?;
        let (p, i) = (s.phase, s.idx);
        let rows = &mut s.rows[p];
        if i < rows.len() {
            rows[i] = value;
        } else {
            if rows.len() >= MAX_ROWS {
                return Err(format!("Max {MAX_ROWS} rows per section."));
            }
            rows.push(value);
        }
        s.idx += 1;
        Ok(())
    }

    pub fn back(&mut self) -> Result<(), String> {
        let s = self.session()?;
        if s.idx > 0 {
            s.idx -= 1;
        } else if s.phase > 0 {
            s.phase -= 1;
            s.idx = s.rows[s.phase].len().saturating_sub(1);
        }
        Ok(())
    }

    /// Finish the current section. Returns the saved record when it was the last section.
    pub fn done_phase(&mut self, today: Date, now: &str, new_id: &str) -> Result<Option<Record>, String> {
        let s = self.session()?;
        if s.phase + 1 < s.phases.len() {
            s.phase += 1;
            s.idx = s.rows[s.phase].len(); // resume after rows already counted (if coming back)
            return Ok(None);
        }
        let s = self.session.take().expect("checked above");
        let rec = Record { id: new_id.to_string(), date: today, finished_at: now.to_string(), phases: s.phases, rows: s.rows };
        self.history.insert(0, rec.clone());
        self.history.truncate(MAX_HISTORY);
        Ok(Some(rec))
    }

    pub fn discard(&mut self) {
        self.session = None;
    }

    pub fn delete_record(&mut self, id: &str) {
        self.history.retain(|r| r.id != id);
    }

    pub fn reopen(&mut self, id: &str) -> Result<(), String> {
        if self.session.is_some() {
            return Err("Finish or discard the count in progress first.".into());
        }
        let pos = self.history.iter().position(|r| r.id == id).ok_or("Count not found.")?;
        let r = self.history.remove(pos);
        let last = r.phases.len() - 1;
        let idx = r.rows[last].len();
        self.session = Some(Session { started_at: r.finished_at, phases: r.phases, rows: r.rows, phase: last, idx });
        Ok(())
    }

    // ---------------------------------------------------------- views

    pub fn view(&self) -> CountView<'_> {
        let active = self.session.as_ref().map(|s| {
            let ph = &s.phases[s.phase];
            let rows = &s.rows[s.phase];
            let prev = if s.idx > 0 {
                Some((format!("{} · Row {}", ph.name, s.idx), rows[s.idx - 1]))
            } else {
                (0..s.phase).rev().find_map(|p| {
                    s.rows[p].last().map(|v| (format!("{} · Row {}", s.phases[p].name, s.rows[p].len()), *v))
                })
            };
            let running: u64 = s.phases.iter().zip(&s.rows).map(|(p, r)| r.iter().map(|&v| v as u64).sum::<u64>() * p.mult as u64).sum();
            ActiveView {
                phase: s.phase,
                phase_count: s.phases.len(),
                idx: s.idx,
                phase_name: &ph.name,
                unit: &ph.unit,
                mult: ph.mult,
                label: format!("{} · Row {}", ph.name, s.idx + 1),
                rows_in_phase: rows.len(),
                phase_raw: rows.iter().map(|&v| v as u64).sum(),
                current: rows.get(s.idx).copied(),
                prev,
                is_last: s.phase + 1 == s.phases.len(),
                can_back: s.phase > 0 || s.idx > 0,
                running_packs: running,
                started_at: &s.started_at,
            }
        });
        let history = self
            .history
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let total = r.total_packs();
                RecordView {
                    id: &r.id,
                    date: r.date,
                    weekday: r.date.weekday_name(),
                    finished_at: &r.finished_at,
                    total_packs: total,
                    delta: self.history.get(i + 1).map(|prev| total as i64 - prev.total_packs() as i64),
                    sections: r
                        .phases
                        .iter()
                        .zip(&r.rows)
                        .map(|(p, rows)| {
                            let raw: u64 = rows.iter().map(|&v| v as u64).sum();
                            SectionView { name: &p.name, unit: &p.unit, mult: p.mult, rows: rows.len(), raw, packs: raw * p.mult as u64 }
                        })
                        .collect(),
                }
            })
            .collect();
        CountView { phases: &self.phases, active, history }
    }

    pub fn csv(&self, id: &str) -> Option<String> {
        let r = self.history.iter().find(|r| r.id == id)?;
        let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
        let mut lines = vec![format!("Count date,{}", r.date), "Section,Row,Entered,Packs".to_string()];
        for (p, rows) in r.phases.iter().zip(&r.rows) {
            for (i, v) in rows.iter().enumerate() {
                lines.push(format!("{},{},{},{}", q(&p.name), i + 1, v, *v as u64 * p.mult as u64));
            }
        }
        for (p, rows) in r.phases.iter().zip(&r.rows) {
            let raw: u64 = rows.iter().map(|&v| v as u64).sum();
            lines.push(format!("{},,{},{}", q(&format!("{} Total", p.name)), raw, raw * p.mult as u64));
        }
        lines.push(format!("\"GRAND TOTAL (packs)\",,,{}", r.total_packs()));
        Some(lines.join("\r\n") + "\r\n")
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ActiveView<'a> {
    pub phase: usize,
    pub phase_count: usize,
    pub idx: usize,
    pub phase_name: &'a str,
    pub unit: &'a str,
    pub mult: u32,
    pub label: String,
    pub rows_in_phase: usize,
    pub phase_raw: u64,
    pub current: Option<u32>,
    pub prev: Option<(String, u32)>,
    pub is_last: bool,
    pub can_back: bool,
    pub running_packs: u64,
    pub started_at: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SectionView<'a> {
    pub name: &'a str,
    pub unit: &'a str,
    pub mult: u32,
    pub rows: usize,
    pub raw: u64,
    pub packs: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordView<'a> {
    pub id: &'a str,
    pub date: Date,
    pub weekday: &'static str,
    pub finished_at: &'a str,
    pub total_packs: u64,
    pub delta: Option<i64>,
    pub sections: Vec<SectionView<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountView<'a> {
    pub phases: &'a [Phase],
    pub active: Option<ActiveView<'a>>,
    pub history: Vec<RecordView<'a>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn today() -> Date {
        Date::parse_iso("2026-12-01").unwrap()
    }

    #[test]
    fn full_count_flow() {
        let mut c = CigCount::default();
        c.start("t0");
        c.enter(10).unwrap();
        c.enter(12).unwrap();
        assert!(c.done_phase(today(), "t1", "x").unwrap().is_none()); // -> cage
        c.enter(3).unwrap(); // 3 cartons = 30 packs
        c.done_phase(today(), "t1", "x").unwrap(); // -> loose
        c.enter(0).unwrap();
        c.done_phase(today(), "t1", "x").unwrap(); // -> display
        c.enter(5).unwrap();
        let rec = c.done_phase(today(), "t2", "rec1").unwrap().unwrap();
        assert_eq!(rec.total_packs(), 10 + 12 + 30 + 0 + 5);
        assert!(c.session.is_none());
        assert_eq!(c.history.len(), 1);
        let csv = c.csv("rec1").unwrap();
        assert!(csv.contains("\"Cage Cartons\",1,3,30"));
        assert!(csv.ends_with("\"GRAND TOTAL (packs)\",,,57\r\n"));
    }

    #[test]
    fn back_then_done_keeps_rows() {
        let mut c = CigCount::default();
        c.start("t0");
        for v in [1, 2, 3] {
            c.enter(v).unwrap();
        }
        c.back().unwrap();
        c.back().unwrap(); // fixing row 2
        c.enter(20).unwrap();
        c.done_phase(today(), "t", "x").unwrap();
        assert_eq!(c.session.as_ref().unwrap().rows[0], vec![1, 20, 3]);
        // back across a phase boundary lands on the last row of the previous phase
        c.back().unwrap();
        let s = c.session.as_ref().unwrap();
        assert_eq!((s.phase, s.idx), (0, 2));
        let v = c.view();
        assert_eq!(v.active.as_ref().unwrap().current, Some(3));
    }

    #[test]
    fn history_delta_and_roundtrip() {
        let mut c = CigCount::default();
        for (id, v) in [("a", 100), ("b", 90)] {
            c.start("t");
            c.enter(v).unwrap();
            for _ in 0..4 {
                c.done_phase(today(), id, id).unwrap();
            }
        }
        let view = c.view();
        assert_eq!(view.history[0].delta, Some(-10));
        let json = serde_json::to_value(&c).unwrap();
        assert_eq!(CigCount::from_value(&json), c);
    }

    #[test]
    fn phase_editing_validates() {
        let mut c = CigCount::default();
        assert!(c.set_phases("[]").is_err());
        assert!(c.set_phases(r#"[{"name":"","unit":"packs","mult":1}]"#).is_err());
        assert!(c.set_phases(r#"[{"name":"Cage","unit":"cartons","mult":0}]"#).is_err());
        c.set_phases(r#"[{"name":"Wall","unit":"","mult":"1"},{"name":"Cage","unit":"cartons","mult":10}]"#).unwrap();
        assert_eq!(c.phases[0].unit, "packs");
        assert_eq!(c.phases.len(), 2);
    }

    #[test]
    fn reopen_last_count() {
        let mut c = CigCount::default();
        c.start("t");
        c.enter(7).unwrap();
        for _ in 0..4 {
            c.done_phase(today(), "t", "r").unwrap();
        }
        c.reopen("r").unwrap();
        assert!(c.history.is_empty());
        c.enter(3).unwrap(); // add a display row
        let rec = c.done_phase(today(), "t2", "r2").unwrap().unwrap();
        assert_eq!(rec.total_packs(), 10);
    }
}
