//! Invented candles. Weekdays only, NOT an exchange holiday calendar.
use artha_domain::Bar;
use chrono::{Datelike, NaiveDate, Weekday};

pub fn bars() -> Vec<Bar> {
    let days = NaiveDate::from_ymd_opt(2025, 1, 6)
        .unwrap()
        .iter_days()
        .filter(|day| !matches!(day.weekday(), Weekday::Sat | Weekday::Sun))
        .take(90)
        .collect::<Vec<_>>();
    let mut output = Vec::with_capacity(days.len() * 4);
    for (symbol, mut prior, drift, mut seed) in [
        ("NSE:ALPHA", 18_000, 18, 7u64),
        ("NSE:BETA", 43_000, -12, 37),
        ("NSE:GAMMA", 9_000, 2, 53),
        ("BSE:900001", 28_000, 25, 101),
    ] {
        // Stable integer-only variation, independent of platform and date.
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as i64
        };
        for date in &days {
            let open = prior + next() % 65 - 32;
            let close = open + drift + next() % 231 - 115;
            output.push(Bar {
                instrument: symbol.to_owned(),
                date: date.to_string(),
                open_paise: open,
                close_paise: close,
                high_paise: open.max(close) + next() % 89 + 5,
                low_paise: open.min(close) - next() % 74 - 5,
                volume: 30_000 + (next() % 250_000) as u64,
            });
            prior = close;
        }
    }
    output
}
