//! Illustrative demo data relative to "today" so new users see every screen populated.

use crate::date::Date;
use crate::model::*;

const DAYS: i32 = 70;
pub const SAMPLE_COUNT_PREFIX: &str = "count-sample-";

pub fn build(today: Date) -> Data {
    let mut data = Data { is_sample: true, ..Default::default() };
    let start = today.add_days(-DAYS);
    // Sun..Sat base volume; Fri/Sat heaviest, Mon softest.
    let base = [158.0, 142.0, 148.0, 156.0, 168.0, 205.0, 214.0];
    for i in 0..DAYS {
        let date = start.add_days(i);
        let wd = date.weekday() as usize;
        let climb = (i as f64 * 0.65).round();
        let wave = ((i as f64 * 1.15).sin() * 9.0).round();
        let mut count = (base[wd] + climb + wave).max(85.0) as u32;
        let mut status = Status::Normal;
        let mut note = String::new();
        match i {
            13 => {
                status = Status::Flagged;
                count = 64;
                note = "Register batch interrupted before midnight closeout".into();
            }
            21 => {
                status = Status::Weather;
                count = 112;
                note = "Heavy rainstorm & local road work".into();
            }
            31 => {
                status = Status::Holiday;
                count = 196;
                note = "Start-of-month / payday traffic bump".into();
            }
            49 => {
                status = Status::Flagged;
                count = 91;
                note = "Backup closeout sheet missing evening terminal".into();
            }
            _ if wd == 5 || wd == 6 => note = "Weekend rush: strongest floor & register coverage".into(),
            _ => {}
        }
        data.entries.insert(date, Entry { date, count, status, note, updated_at: None });
    }

    data.events = vec![
        RepeatEvent {
            id: "evt-sample-fri-delivery".into(),
            title: "Weekly Vendor Delivery".into(),
            vendor: "Heartland Wholesale".into(),
            mode: EventMode::Weekly,
            weekdays: vec![5],
            specific_date: None,
            start_date: Some(start),
            notes: "Friday morning drop: stage backroom, add register backup".into(),
            active: true,
        },
        RepeatEvent {
            id: "evt-sample-mon-review".into(),
            title: "Schedule & Order Review".into(),
            vendor: "Store Ops".into(),
            mode: EventMode::Weekly,
            weekdays: vec![1],
            specific_date: None,
            start_date: Some(start),
            notes: "Review last week's closeouts; set A-team for Fri/Sat".into(),
            active: true,
        },
        RepeatEvent {
            id: "evt-sample-oneoff".into(),
            title: "Month-End Count Check".into(),
            vendor: String::new(),
            mode: EventMode::Oneoff,
            weekdays: vec![],
            specific_date: Some(today.add_days(4)),
            start_date: None,
            notes: "Verify closeout completeness and next week's shift board".into(),
            active: true,
        },
    ];

    let todo = |id: &str, title: &str, due: Option<i32>, p: Priority, tag: &str, done: bool| Todo {
        id: id.into(),
        title: title.into(),
        due_date: due.map(|d| today.add_days(d)),
        priority: p,
        tag: tag.into(),
        completed: done,
        created_at: format!("{}T08:00:00.000Z", today.add_days(-2)),
        completed_at: done.then(|| format!("{}T09:00:00.000Z", today.add_days(-1))),
    };
    data.todos = vec![
        todo("todo-sample-1", "Confirm Friday delivery window with Heartland", Some(0), Priority::High, "Vendor", false),
        todo("todo-sample-2", "Move strongest closer to Saturday night", Some(2), Priority::Normal, "Staffing", false),
        todo("todo-sample-3", "Recount register 2 drawer variance", Some(-1), Priority::High, "Admin", false),
        todo("todo-sample-4", "Order receipt paper rolls", None, Priority::Low, "Inventory", true),
    ];
    // Two weekly cigarette counts so the history and "vs last count" show up.
    let phases = crate::count::default_phases();
    data.count.history = [(7, 0i32), (14, 1)]
        .iter()
        .map(|&(ago, k)| {
            let d = today.add_days(-ago);
            let racks: Vec<u32> = (0..8).map(|i| 38 + ((i * 7 + k * 5) % 13) as u32).collect();
            crate::count::Record {
                id: format!("{SAMPLE_COUNT_PREFIX}{ago}"),
                date: d,
                finished_at: format!("{d}T07:30:00.000Z"),
                phases: phases.clone(),
                rows: vec![racks, vec![42 - k as u32 * 3, 18], vec![26 + k as u32 * 4], vec![64]],
            }
        })
        .collect();
    data
}
