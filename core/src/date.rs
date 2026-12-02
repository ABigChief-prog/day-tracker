//! Calendar dates without a timezone, stored as days since 1970-01-01.
//! Small and dependency-free so the WebAssembly build stays tiny.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::fmt;

pub const WEEKDAY_NAMES: [&str; 7] = [
    "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
];
pub const WEEKDAY_SHORT: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
/// Display order Monday..Sunday using Sunday=0 indexes.
pub const MON_TO_SUN: [u8; 7] = [1, 2, 3, 4, 5, 6, 0];

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct Date(i32);

fn is_leap(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(y) => 29,
        2 => 28,
        _ => 0,
    }
}

// Howard Hinnant's civil date algorithms.
fn days_from_civil(y: i32, m: u32, d: u32) -> i32 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe as i32 - 719_468
}

fn civil_from_days(z: i32) -> (i32, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i32 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

impl Date {
    /// Valid calendar dates between 2000 and 2100 only (catches typos like 0226).
    pub fn from_ymd(y: i32, m: u32, d: u32) -> Option<Self> {
        if !(2000..=2100).contains(&y) || d == 0 || d > days_in_month(y, m) {
            return None;
        }
        Some(Date(days_from_civil(y, m, d)))
    }

    /// Strict `YYYY-MM-DD`.
    pub fn parse_iso(s: &str) -> Option<Self> {
        let b = s.trim().as_bytes();
        if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
            return None;
        }
        let digits = |r: std::ops::Range<usize>| -> Option<u32> {
            let mut n = 0u32;
            for &c in &b[r] {
                if !c.is_ascii_digit() {
                    return None;
                }
                n = n * 10 + (c - b'0') as u32;
            }
            Some(n)
        };
        Self::from_ymd(digits(0..4)? as i32, digits(5..7)?, digits(8..10)?)
    }

    /// Accepts `YYYY-MM-DD`, `YYYY/MM/DD`, `M/D/YYYY`, `M/D/YY` and `M/D` (uses `default_year`).
    pub fn parse_flexible(s: &str, default_year: i32) -> Option<Self> {
        let s = s.trim();
        if let Some(d) = Self::parse_iso(s) {
            return Some(d);
        }
        let parts: Vec<&str> = s.split(['/', '-', '.']).map(str::trim).collect();
        if parts.iter().any(|p| p.is_empty() || !p.bytes().all(|c| c.is_ascii_digit()) || p.len() > 4) {
            return None;
        }
        let n: Vec<u32> = parts.iter().filter_map(|p| p.parse().ok()).collect();
        match (parts.len(), parts.first().map(|p| p.len())) {
            (3, Some(4)) => Self::from_ymd(n[0] as i32, n[1], n[2]),
            (3, _) => {
                let y = if parts[2].len() <= 2 { 2000 + n[2] as i32 } else { n[2] as i32 };
                Self::from_ymd(y, n[0], n[1])
            }
            (2, _) => Self::from_ymd(default_year, n[0], n[1]),
            _ => None,
        }
    }

    /// For servers: days since 1970-01-01 (e.g. unix seconds / 86400).
    pub fn from_days_since_epoch(days: i32) -> Self {
        Date(days)
    }

    pub fn ymd(self) -> (i32, u32, u32) {
        civil_from_days(self.0)
    }

    /// 0 = Sunday … 6 = Saturday.
    pub fn weekday(self) -> u8 {
        (self.0 + 4).rem_euclid(7) as u8
    }

    pub fn weekday_name(self) -> &'static str {
        WEEKDAY_NAMES[self.weekday() as usize]
    }

    pub fn add_days(self, n: i32) -> Self {
        Date(self.0 + n)
    }

    pub fn iso(self) -> String {
        let (y, m, d) = self.ymd();
        format!("{y:04}-{m:02}-{d:02}")
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.iso())
    }
}

impl Serialize for Date {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.iso())
    }
}

impl<'de> Deserialize<'de> for Date {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Date::parse_iso(&s).ok_or_else(|| serde::de::Error::custom(format!("invalid date {s}")))
    }
}

pub fn weekday_from_name(s: &str) -> Option<u8> {
    let s = s.trim().to_ascii_lowercase();
    if s.len() < 3 || !s.bytes().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    WEEKDAY_NAMES
        .iter()
        .position(|n| n.to_ascii_lowercase().starts_with(&s) || (s == "weds" && *n == "Wednesday"))
        .map(|i| i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_weekday() {
        let d = Date::parse_iso("2026-12-01").unwrap();
        assert_eq!(d.iso(), "2026-12-01");
        assert_eq!(d.weekday_name(), "Tuesday");
        assert_eq!(Date::parse_iso("1970-01-01"), None); // outside supported range
        assert_eq!(d.add_days(31).iso(), "2027-01-01");
        assert_eq!(Date::parse_iso("2028-02-29").unwrap().add_days(1).iso(), "2028-03-01");
    }

    #[test]
    fn rejects_bad_dates() {
        assert!(Date::parse_iso("2026-02-30").is_none());
        assert!(Date::parse_iso("2026-13-01").is_none());
        assert!(Date::parse_iso("2026-1-01").is_none());
        assert!(Date::parse_iso("２026-01-01").is_none());
    }

    #[test]
    fn flexible_formats() {
        assert_eq!(Date::parse_flexible("12/1", 2026).unwrap().iso(), "2026-12-01");
        assert_eq!(Date::parse_flexible("10/5/26", 2025).unwrap().iso(), "2026-10-05");
        assert_eq!(Date::parse_flexible("10/05/2026", 2025).unwrap().iso(), "2026-10-05");
        assert_eq!(Date::parse_flexible("2026/10/05", 2025).unwrap().iso(), "2026-10-05");
        assert!(Date::parse_flexible("hello", 2026).is_none());
    }

    #[test]
    fn weekday_names() {
        assert_eq!(weekday_from_name("Monday"), Some(1));
        assert_eq!(weekday_from_name("sat"), Some(6));
        assert_eq!(weekday_from_name("Thurs"), Some(4));
        assert_eq!(weekday_from_name("rain"), None);
    }
}
