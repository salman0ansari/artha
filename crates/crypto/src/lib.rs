//! Historical, venue-scoped crypto spot candles for local research.
//!
//! A quote is the number of quote units per one base unit. A volume is a
//! quantity of base units. No FX, session, lot or exchange assumptions are
//! inferred. No remote calls, accounts, orders or stock workspace writes.
pub mod backtest;
mod csv;
mod decimal;

use anyhow::{Context, Result, bail, ensure};
use chrono::NaiveDateTime;
use serde::Serialize;

pub use csv::{CSV_HEADER, load_csv, read_csv};
pub use decimal::Decimal;

pub const DEMO_CSV: &str = include_str!("../fixtures/crypto.csv");

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Candle {
    /// Inclusive start, UTC. A candle is not known at its start.
    pub start_utc: String,
    pub epoch_seconds: i64,
    pub open: Decimal,
    pub high: Decimal,
    pub low: Decimal,
    pub close: Decimal,
    /// Base units, not price × quantity, INR, or a trade count.
    pub volume: Decimal,
    /// Count between this candle and the preceding observed one in this view.
    pub missing_before: u64,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Series {
    pub venue: String,
    pub pair: String,
    pub base: String,
    pub quote: String,
    pub interval: String,
    pub source: String,
    pub bars: Vec<Candle>,
    pub missing_intervals: u64,
}

/// Optional price adapter for an INR-denominated daily research model.
/// The caller keeps the original venue/pair key and provenance. Never pass
/// this as equity data or interpret base-volume atoms as a share count.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InrCandle {
    pub date: String,
    pub open_paise: i64,
    pub high_paise: i64,
    pub low_paise: i64,
    pub close_paise: i64,
    /// Observed base volume in units of 10^-8 of one coin.
    pub volume: Option<u64>,
}

impl Series {
    /// A local identity, not proof of a listing on any venue.
    pub fn key(&self) -> String {
        format!("{}:{}@{}", self.venue, self.pair, self.interval)
    }

    /// Filter by *start* time, inclusively. Bare YYYY-MM-DD bounds refer to
    /// whole UTC calendar days. Never fabricates leading/trailing candles.
    pub fn window(&self, from_utc: Option<&str>, through_utc: Option<&str>) -> Result<Self> {
        let start = bound(from_utc, "00:00:00", i64::MIN)?;
        let end = bound(through_utc, "23:59:59", i64::MAX)?;
        ensure!(start <= end, "reversed UTC window");
        let first = self.bars.partition_point(|bar| bar.epoch_seconds < start);
        let stop = self.bars.partition_point(|bar| bar.epoch_seconds <= end);
        ensure!(first < stop, "no observed crypto candles in UTC window");
        let mut bars = self.bars[first..stop].to_vec();
        bars[0].missing_before = 0;
        Ok(Self {
            venue: self.venue.clone(),
            pair: self.pair.clone(),
            base: self.base.clone(),
            quote: self.quote.clone(),
            interval: self.interval.clone(),
            source: self.source.clone(),
            missing_intervals: bars.iter().map(|bar| bar.missing_before).sum(),
            bars,
        })
    }

    fn validate_daily(&self) -> Result<()> {
        let (base, quote) = identity(&self.venue, &self.pair)?;
        ensure!(
            base == self.base && quote == self.quote,
            "inconsistent base or quote asset"
        );
        ensure!(
            self.interval == "1d",
            "requires 1d UTC candles; no interval conversion"
        );
        ensure!(
            !self.source.trim().is_empty(),
            "missing crypto source label"
        );
        ensure!(!self.bars.is_empty(), "no crypto candles");
        let mut previous = None;
        let mut missing = 0;
        for bar in &self.bars {
            let epoch = timestamp(&bar.start_utc)?;
            ensure!(epoch == bar.epoch_seconds, "inconsistent UTC timestamp");
            let gap = bar.check(86_400, previous)?;
            ensure!(bar.missing_before == gap, "inconsistent candle gap");
            missing += gap;
            previous = Some(epoch);
        }
        ensure!(
            missing == self.missing_intervals,
            "inconsistent series gap count"
        );
        Ok(())
    }

    /// Exact adapter only: UTC calendar-day bars already quoted in INR, with
    /// all prices representable in integer paise. Preserve observations and
    /// encode volume as base atoms, not whole coins. Not an NSE/BSE Bar.
    pub fn inr_daily(&self) -> Result<Vec<InrCandle>> {
        self.validate_daily()?;
        ensure!(
            self.quote == "INR",
            "requires INR prices; no currency conversion"
        );
        self.bars
            .iter()
            .map(|bar| {
                Ok(InrCandle {
                    date: bar.start_utc[..10].to_owned(),
                    open_paise: bar.open.inr_paise()?,
                    high_paise: bar.high.inr_paise()?,
                    low_paise: bar.low.inr_paise()?,
                    close_paise: bar.close.inr_paise()?,
                    volume: Some(
                        u64::try_from(bar.volume.atoms())
                            .context("base atom volume exceeds u64 range")?,
                    ),
                })
            })
            .collect()
    }
}

impl Candle {
    fn check(&self, step: i64, previous: Option<i64>) -> Result<u64> {
        ensure!(
            self.low.atoms() > 0
                && self.low <= self.open.min(self.close)
                && self.open.max(self.close) <= self.high,
            "expected positive OHLC with open and close inside low and high"
        );
        ensure!(
            self.epoch_seconds % step == 0,
            "start_utc must align to the UTC interval"
        );
        let Some(last) = previous else { return Ok(0) };
        ensure!(
            self.epoch_seconds > last,
            "duplicate or out-of-order candle start in this series"
        );
        // Both times are canonical four-digit calendar years and UTC-aligned.
        Ok(((self.epoch_seconds - last) / step - 1) as u64)
    }
}

fn identity<'a>(venue: &str, pair: &'a str) -> Result<(&'a str, &'a str)> {
    let alnum = |c: u8| c.is_ascii_uppercase() || c.is_ascii_digit();
    ensure!(
        (1..=24).contains(&venue.len())
            && !matches!(venue, "NSE" | "BSE")
            && alnum(venue.as_bytes()[0])
            && alnum(venue.as_bytes()[venue.len() - 1])
            && venue.bytes().all(|c| alnum(c) || matches!(c, b'-' | b'_')),
        "expected a canonical crypto venue (1-24 uppercase ASCII letters/digits or internal -_)"
    );
    let (base, quote) = pair.split_once('/').context("expected BASE/QUOTE")?;
    ensure!(
        base != quote
            && [base, quote]
                .iter()
                .all(|asset| (1..=16).contains(&asset.len()) && asset.bytes().all(alnum)),
        "expected different BASE/QUOTE assets (1-16 uppercase ASCII letters or digits each)"
    );
    Ok((base, quote))
}

fn interval_seconds(interval: &str) -> Result<i64> {
    Ok(match interval {
        "1s" => 1,
        "1m" => 60,
        "3m" => 180,
        "5m" => 300,
        "15m" => 900,
        "30m" => 1_800,
        "1h" => 3_600,
        "2h" => 7_200,
        "4h" => 14_400,
        "6h" => 21_600,
        "8h" => 28_800,
        "12h" => 43_200,
        "1d" => 86_400,
        _ => bail!("expected 1s, 1m, 3m, 5m, 15m, 30m, 1h, 2h, 4h, 6h, 8h, 12h or 1d"),
    })
}

fn bound(value: Option<&str>, time: &str, default: i64) -> Result<i64> {
    match value {
        Some(day) if day.len() == 10 => timestamp(&format!("{day}T{time}Z")),
        Some(value) => timestamp(value),
        None => Ok(default),
    }
}

fn timestamp(value: &str) -> Result<i64> {
    const FORMAT: &str = "%Y-%m-%dT%H:%M:%SZ";
    const EXPECTED: &str = "expected a valid YYYY-MM-DDTHH:MM:SSZ timestamp";
    let canonical = value.len() == 20
        && !value.starts_with("0000")
        && value.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b'T',
            13 | 16 => b == b':',
            19 => b == b'Z',
            _ => b.is_ascii_digit(),
        });
    ensure!(canonical, EXPECTED);
    let time = NaiveDateTime::parse_from_str(value, FORMAT)
        .context(EXPECTED)?
        .and_utc();
    // chrono can encode leap seconds as an extra billion nanoseconds. They
    // have no unique POSIX-second key, so don't collapse them into a neighbor.
    ensure!(time.timestamp_subsec_nanos() == 0, EXPECTED);
    Ok(time.timestamp())
}
