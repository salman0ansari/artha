//! Latest NAV text reports, not the separate historical-report layout.
use super::{Batch, Error, Result, read_file};
use chrono::NaiveDate;
use serde::Serialize;
use std::{collections::HashSet, path::Path};

const LIMIT: usize = 16 * 1024 * 1024;
const MAX_ROWS: usize = 100_000;
const PREFIX: [&str; 4] = [
    "Scheme Code",
    "ISIN Div Payout/ ISIN Growth",
    "ISIN Div Reinvestment",
    "Scheme Name",
];

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Nav {
    pub scheme_code: String,
    pub scheme_name: String,
    pub isin_growth_or_payout: Option<String>,
    pub isin_reinvestment: Option<String>,
    pub plan: Option<String>,
    pub option: Option<String>,
    /// Exact rupee decimal including sub-paise digits. None is not a zero.
    pub nav_inr: Option<String>,
    /// The record's own effective date, not the import date.
    pub date: String,
}

pub fn read_amfi(path: impl AsRef<Path>) -> Result<Batch<Nav>> {
    parse_amfi(&read_file(path.as_ref(), LIMIT)?)
}

pub fn parse_amfi(raw: &[u8]) -> Result<Batch<Nav>> {
    if raw.len() > LIMIT {
        return Err(Error::TooLarge);
    }
    let text = std::str::from_utf8(raw).map_err(|_| Error::Header)?;
    let mut lines = text.trim_start_matches('\u{feff}').lines().enumerate();
    let (_, header) = lines
        .find(|(_, s)| !s.trim().is_empty())
        .ok_or(Error::Header)?;
    if header.len() > 1024 {
        return Err(Error::Header);
    }
    let header: Vec<_> = header.split(';').map(str::trim).collect();
    let width = header.len();
    if !header.starts_with(&PREFIX)
        || !matches!(
            &header[4..],
            ["Net Asset Value", "Date"] | ["Plan", "Option", "Net Asset Value", "Date"]
        )
    {
        return Err(Error::Header);
    }

    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for (index, line) in lines {
        let error = || Error::Nav(index + 1);
        if line.len() > 4096 {
            return Err(Error::TooLarge);
        }
        if line.chars().any(char::is_control) {
            return Err(error());
        }
        // Category/fund house headings are not records. Don't treat a
        // misplaced data row with a missing delimiter as a heading.
        if !line.contains(';') {
            if line
                .trim_start()
                .bytes()
                .take_while(u8::is_ascii_digit)
                .count()
                >= 5
            {
                return Err(error());
            }
            continue;
        }
        if rows.len() >= MAX_ROWS {
            return Err(Error::TooLarge);
        }
        let f: Vec<_> = line.split(';').map(str::trim).collect();
        if f.len() != width
            || f[3].is_empty()
            || f[0].starts_with('0')
            || !(1..=10).contains(&f[0].len())
            || !digits(f[0])
        {
            return Err(error());
        }
        let as_of = f[width - 1];
        if as_of.len() != 11 || !as_of.is_ascii() {
            return Err(error());
        }
        let date = NaiveDate::parse_from_str(as_of, "%d-%b-%Y").map_err(|_| error())?;
        if date.format("%d-%b-%Y").to_string() != as_of
            || as_of.ends_with("-0000")
            || !seen.insert((f[0], date))
        {
            return Err(error());
        }
        let (plan, option) = if width == 8 {
            (optional(f[4]), optional(f[5]))
        } else {
            (None, None)
        };
        let nav_inr = optional(f[width - 2]);
        if nav_inr.as_deref().is_some_and(|nav| !decimal(nav)) {
            return Err(error());
        }
        rows.push(Nav {
            scheme_code: f[0].to_owned(),
            scheme_name: f[3].to_owned(),
            isin_growth_or_payout: optional(f[1]),
            isin_reinvestment: optional(f[2]),
            plan,
            option,
            nav_inr,
            date: date.to_string(),
        });
    }
    Batch::new("amfi-nav-local", raw, rows)
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

fn decimal(s: &str) -> bool {
    let (whole, frac) = s.split_once('.').unwrap_or((s, "0"));
    whole.len() <= 16 && frac.len() <= 8 && digits(whole) && digits(frac)
}

fn optional(value: &str) -> Option<String> {
    (!matches!(value, "" | "-" | "NA" | "N.A." | "N/A")).then(|| value.to_owned())
}
