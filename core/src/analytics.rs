//! Trend, staffing and forecast analytics. Only "Normal" days feed baselines.

use crate::date::{Date, MON_TO_SUN, WEEKDAY_NAMES, WEEKDAY_SHORT};
use crate::model::*;
use serde::Serialize;

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EntryRef {
    pub date: Date,
    pub weekday: &'static str,
    pub count: u32,
}

impl From<&Entry> for EntryRef {
    fn from(e: &Entry) -> Self {
        EntryRef { date: e.date, weekday: e.date.weekday_name(), count: e.count }
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct EventBrief {
    pub id: String,
    pub title: String,
    pub vendor: String,
    pub notes: String,
    pub mode: EventMode,
}

impl From<&RepeatEvent> for EventBrief {
    fn from(e: &RepeatEvent) -> Self {
        EventBrief { id: e.id.clone(), title: e.title.clone(), vendor: e.vendor.clone(), notes: e.notes.clone(), mode: e.mode }
    }
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum Tier {
    #[serde(rename = "A-Team Priority")]
    ATeam,
    #[serde(rename = "Balanced Coverage")]
    Balanced,
    #[serde(rename = "Lean / Training Window")]
    Lean,
    #[serde(rename = "Not Enough Data")]
    NoData,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "kebab-case")]
pub enum Trend {
    Climbing,
    Dipping,
    Steady,
    NeedsData,
}

#[derive(Serialize, Default)]
pub struct FlagCounts {
    pub weather: usize,
    pub holiday: usize,
    pub flagged: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WeekdayStat {
    pub weekday: u8,
    pub name: &'static str,
    pub short: &'static str,
    pub samples: usize,
    pub avg: Option<f64>,
    pub recent_delta: Option<f64>,
    pub tier: Tier,
    pub rank: Option<usize>,
    pub events: Vec<EventBrief>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChartPoint {
    pub date: Date,
    pub weekday: u8,
    pub weekday_name: &'static str,
    pub count: u32,
    pub status: Status,
    pub note: String,
    pub rolling7: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutlookDay {
    pub date: Date,
    pub weekday: &'static str,
    pub is_today: bool,
    pub forecast: Option<f64>,
    pub low: Option<u32>,
    pub high: Option<u32>,
    pub basis: usize,
    pub tier: Tier,
    pub logged: Option<u32>,
    pub events: Vec<EventBrief>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outlier {
    pub date: Date,
    pub weekday: &'static str,
    pub count: u32,
    pub expected: f64,
    pub pct: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Analytics {
    pub today: Date,
    pub total_logged: usize,
    pub clean_days: usize,
    pub flagged_days: usize,
    pub flag_counts: FlagCounts,
    pub latest_clean: Option<EntryRef>,
    pub same_weekday_prev: Option<EntryRef>,
    pub same_weekday_avg: Option<f64>,
    pub same_weekday_samples: usize,
    pub rolling7: Option<f64>,
    pub prior7: Option<f64>,
    pub wow_delta: Option<f64>,
    pub wow_pct: Option<f64>,
    pub trend: Trend,
    pub clean_total: u64,
    pub min_clean: Option<EntryRef>,
    pub max_clean: Option<EntryRef>,
    pub weekdays: Vec<WeekdayStat>,
    pub chart: Vec<ChartPoint>,
    pub outlook: Vec<OutlookDay>,
    pub missing_dates: Vec<Date>,
    pub outliers: Vec<Outlier>,
}

fn mean(it: impl Iterator<Item = u32>) -> Option<f64> {
    let (sum, n) = it.fold((0u64, 0u64), |(s, n), x| (s + x as u64, n + 1));
    (n > 0).then(|| sum as f64 / n as f64)
}

/// Days we ask managers to backfill are limited to this many days back.
const MISSING_LOOKBACK: i32 = 60;
const OUTLIER_LOOKBACK: i32 = 28;
const OUTLIER_THRESHOLD: f64 = 0.35;
const FORECAST_WEEKS: usize = 4;

pub fn compute(data: &Data, today: Date) -> Analytics {
    let all: Vec<&Entry> = data.entries.values().collect();
    let clean: Vec<&Entry> = all.iter().copied().filter(|e| e.status == Status::Normal).collect();

    let mut flag_counts = FlagCounts::default();
    for e in &all {
        match e.status {
            Status::Weather => flag_counts.weather += 1,
            Status::Holiday => flag_counts.holiday += 1,
            Status::Flagged => flag_counts.flagged += 1,
            Status::Normal => {}
        }
    }

    // Latest clean day vs the previous same weekday and that weekday's average.
    let latest = clean.last().copied();
    let (mut same_prev, mut same_avg, mut same_n) = (None, None, 0);
    if let Some(l) = latest {
        let wd = l.date.weekday();
        let prior: Vec<&Entry> = clean[..clean.len() - 1].iter().copied().filter(|e| e.date.weekday() == wd).collect();
        same_n = prior.len();
        same_prev = prior.last().map(|e| EntryRef::from(*e));
        same_avg = mean(prior.iter().map(|e| e.count));
    }

    // 7 clean days vs the 7 clean days before them (needs a full 14).
    let n = clean.len();
    let rolling7 = mean(clean[n.saturating_sub(7)..].iter().map(|e| e.count));
    let (prior7, wow_delta, wow_pct, trend) = if n >= 14 {
        let cur = mean(clean[n - 7..].iter().map(|e| e.count)).unwrap_or(0.0);
        let prev = mean(clean[n - 14..n - 7].iter().map(|e| e.count)).unwrap_or(0.0);
        let delta = cur - prev;
        let pct = (prev > 0.0).then(|| delta / prev * 100.0);
        let trend = if delta >= 2.0 || pct.is_some_and(|p| p >= 1.5) {
            Trend::Climbing
        } else if delta <= -2.0 || pct.is_some_and(|p| p <= -1.5) {
            Trend::Dipping
        } else {
            Trend::Steady
        };
        (Some(prev), Some(delta), pct, trend)
    } else {
        (None, None, None, Trend::NeedsData)
    };

    let clean_total: u64 = clean.iter().map(|e| e.count as u64).sum();
    let min_clean = clean.iter().copied().fold(None::<&Entry>, |m, e| match m {
        Some(x) if x.count <= e.count => Some(x),
        _ => Some(e),
    });
    let max_clean = clean.iter().copied().fold(None::<&Entry>, |m, e| match m {
        Some(x) if x.count >= e.count => Some(x),
        _ => Some(e),
    });

    // Weekday baselines & staffing tiers.
    let mut by_wd: [Vec<&Entry>; 7] = Default::default();
    for e in &clean {
        by_wd[e.date.weekday() as usize].push(e);
    }
    let avgs: Vec<Option<f64>> = by_wd.iter().map(|l| mean(l.iter().map(|e| e.count))).collect();
    let mut ranked: Vec<(usize, f64)> = avgs.iter().enumerate().filter_map(|(i, a)| a.map(|a| (i, a))).collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    let active = ranked.len();
    let top = if active > 0 { ((active as f64 * 0.3).ceil() as usize).max(1) } else { 0 };
    let low = if active >= 3 { ((active as f64 * 0.3).floor() as usize).max(1) } else { 0 };
    let mut tiers = [Tier::NoData; 7];
    let mut ranks = [None; 7];
    for (pos, (wd, _)) in ranked.iter().enumerate() {
        ranks[*wd] = Some(pos + 1);
        tiers[*wd] = if pos < top {
            Tier::ATeam
        } else if pos >= active - low {
            Tier::Lean
        } else {
            Tier::Balanced
        };
    }
    let weekdays = MON_TO_SUN
        .iter()
        .map(|&wd| {
            let list = &by_wd[wd as usize];
            let recent_delta = (list.len() >= 2).then(|| {
                let half = list.len() / 2;
                mean(list[half..].iter().map(|e| e.count)).unwrap_or(0.0) - mean(list[..half].iter().map(|e| e.count)).unwrap_or(0.0)
            });
            WeekdayStat {
                weekday: wd,
                name: WEEKDAY_NAMES[wd as usize],
                short: WEEKDAY_SHORT[wd as usize],
                samples: list.len(),
                avg: avgs[wd as usize],
                recent_delta,
                tier: tiers[wd as usize],
                rank: ranks[wd as usize],
                events: data
                    .events
                    .iter()
                    .filter(|e| e.active && e.mode == EventMode::Weekly && e.weekdays.contains(&wd))
                    .map(EventBrief::from)
                    .collect(),
            }
        })
        .collect();

    // Chart series with the clean 7-day rolling average.
    let mut window: Vec<u32> = Vec::new();
    let chart = all
        .iter()
        .map(|e| {
            if e.status == Status::Normal {
                window.push(e.count);
            }
            ChartPoint {
                date: e.date,
                weekday: e.date.weekday(),
                weekday_name: e.date.weekday_name(),
                count: e.count,
                status: e.status,
                note: e.note.clone(),
                rolling7: mean(window[window.len().saturating_sub(7)..].iter().copied()),
            }
        })
        .collect();

    // Next 7 days: forecast from the last few clean same-weekday days before today.
    let outlook = (0..7)
        .map(|i| {
            let d = today.add_days(i);
            let wd = d.weekday() as usize;
            let hist: Vec<u32> = by_wd[wd].iter().filter(|e| e.date < today).rev().take(FORECAST_WEEKS).map(|e| e.count).collect();
            OutlookDay {
                date: d,
                weekday: d.weekday_name(),
                is_today: i == 0,
                forecast: mean(hist.iter().copied()),
                low: hist.iter().copied().min(),
                high: hist.iter().copied().max(),
                basis: hist.len(),
                tier: tiers[wd],
                logged: data.entries.get(&d).map(|e| e.count),
                events: data.events_on(d).map(EventBrief::from).collect(),
            }
        })
        .collect();

    // Unlogged days between the first entry and yesterday (recent first).
    let mut missing_dates = Vec::new();
    if let Some(first) = all.first() {
        let start = first.date.max(today.add_days(-MISSING_LOOKBACK));
        let mut d = today.add_days(-1);
        while d >= start {
            if !data.entries.contains_key(&d) {
                missing_dates.push(d);
            }
            d = d.add_days(-1);
        }
    }

    // Recent "Normal" days far off their weekday norm: likely a closeout problem worth flagging.
    let cutoff = today.add_days(-OUTLIER_LOOKBACK);
    let mut outliers: Vec<Outlier> = clean
        .iter()
        .filter(|e| e.date >= cutoff)
        .filter_map(|e| {
            let others: Vec<u32> = by_wd[e.date.weekday() as usize].iter().filter(|o| o.date != e.date).map(|o| o.count).collect();
            if others.len() < 3 {
                return None;
            }
            let expected = mean(others.into_iter())?;
            let pct = (e.count as f64 - expected) / expected;
            (expected > 0.0 && pct.abs() >= OUTLIER_THRESHOLD).then(|| Outlier {
                date: e.date,
                weekday: e.date.weekday_name(),
                count: e.count,
                expected,
                pct: pct * 100.0,
            })
        })
        .collect();
    outliers.reverse();
    outliers.truncate(5);

    Analytics {
        today,
        total_logged: all.len(),
        clean_days: clean.len(),
        flagged_days: all.len() - clean.len(),
        flag_counts,
        latest_clean: latest.map(EntryRef::from),
        same_weekday_prev: same_prev,
        same_weekday_avg: same_avg,
        same_weekday_samples: same_n,
        rolling7,
        prior7,
        wow_delta,
        wow_pct,
        trend,
        clean_total,
        min_clean: min_clean.map(EntryRef::from),
        max_clean: max_clean.map(EntryRef::from),
        weekdays,
        chart,
        outlook,
        missing_dates,
        outliers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    #[test]
    fn sample_data_analytics() {
        let today = Date::parse_iso("2026-12-01").unwrap();
        let data = sample::build(today);
        let a = compute(&data, today);
        assert!(a.clean_days > 50);
        assert_eq!(a.trend, Trend::Climbing);
        let sat = a.weekdays.iter().find(|w| w.weekday == 6).unwrap();
        assert_eq!(sat.tier, Tier::ATeam);
        let mon = a.weekdays.iter().find(|w| w.weekday == 1).unwrap();
        assert_eq!(mon.tier, Tier::Lean);
        assert_eq!(a.outlook.len(), 7);
        assert!(a.outlook.iter().all(|o| o.forecast.is_some()));
        assert!(a.missing_dates.is_empty());
    }

    #[test]
    fn empty_and_tiny_data() {
        let today = Date::parse_iso("2026-12-01").unwrap();
        let mut data = Data::default();
        let a = compute(&data, today);
        assert_eq!(a.trend, Trend::NeedsData);
        assert!(a.latest_clean.is_none());
        let e = Entry { date: today.add_days(-3), count: 100, status: Status::Normal, note: String::new(), updated_at: None };
        data.entries.insert(e.date, e);
        let a = compute(&data, today);
        assert_eq!(a.missing_dates.len(), 2);
        assert_eq!(a.weekdays.iter().filter(|w| w.tier == Tier::ATeam).count(), 1);
        assert_eq!(a.weekdays.iter().filter(|w| w.tier == Tier::NoData).count(), 6);
    }

    #[test]
    fn outlier_detection() {
        let today = Date::parse_iso("2026-12-01").unwrap();
        let mut data = Data::default();
        for w in 1..=5 {
            let d = today.add_days(-7 * w);
            let count = if w == 1 { 40 } else { 200 };
            data.entries.insert(d, Entry { date: d, count, status: Status::Normal, note: String::new(), updated_at: None });
        }
        let a = compute(&data, today);
        assert_eq!(a.outliers.len(), 1);
        assert_eq!(a.outliers[0].count, 40);
    }
}
