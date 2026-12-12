use crate::{Indicators, ScreenQuery, indicators::rows};
use anyhow::{Result, ensure};
use artha_domain::Bar;
use serde::Serialize;
use std::collections::BTreeMap;

/// Bounds are inclusive. A requested measurement must exist to pass the filter.
/// Return thresholds use the previous *observed* close, expressed as a percent.
#[derive(Debug, Default, Clone, Serialize)]
pub struct ScreenFilter {
    pub min_volume: Option<u64>,
    pub min_return_pct: Option<f64>,
    pub max_return_pct: Option<f64>,
    pub min_rsi: Option<f64>,
    pub max_rsi: Option<f64>,
    pub above_sma_20: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ScreenRow {
    pub instrument: String,
    pub volume: u64,
    pub latest: Indicators,
}

impl ScreenFilter {
    /// Check all bounds before starting a scan, even if there are no instruments.
    pub fn validate(&self) -> Result<()> {
        for (lo, hi) in [
            (self.min_return_pct, self.max_return_pct),
            (self.min_rsi, self.max_rsi),
        ] {
            ensure!(
                lo.is_none_or(f64::is_finite) && hi.is_none_or(f64::is_finite),
                "screen bounds must be finite"
            );
            ensure!(
                lo.zip(hi).is_none_or(|(a, b)| a <= b),
                "minimum exceeds maximum"
            );
        }
        for value in [self.min_rsi, self.max_rsi].into_iter().flatten() {
            ensure!(
                (0.0..=100.0).contains(&value),
                "RSI bound must be between 0 and 100"
            );
        }
        Ok(())
    }

    fn matches(&self, latest: &Indicators, volume: u64) -> bool {
        let within = |value: Option<f64>, min: Option<f64>, max: Option<f64>| {
            min.is_none_or(|n| value.is_some_and(|v| v >= n))
                && max.is_none_or(|n| value.is_some_and(|v| v <= n))
        };
        self.min_volume.is_none_or(|n| volume >= n)
            && within(
                latest.return_1_pct,
                self.min_return_pct,
                self.max_return_pct,
            )
            && within(latest.rsi_14, self.min_rsi, self.max_rsi)
    }
}

pub(super) fn close_sum(group: &[&Bar], period: usize) -> Option<i128> {
    let start = group.len().checked_sub(period)?;
    Some(
        group[start..]
            .iter()
            .map(|b| i128::from(b.close_paise))
            .sum(),
    )
}

/// Group unordered local bars by instrument. Each instrument's own last known
/// date is retained, not silently carried forward to a common market date.
pub fn screen(bars: &[Bar], filter: &ScreenFilter) -> Result<Vec<ScreenRow>> {
    screen_query(bars, filter, &ScreenQuery::default())
}

/// Like [`screen`], but all comparisons in `query` must pass as well.
pub fn screen_query(
    bars: &[Bar],
    filter: &ScreenFilter,
    query: &ScreenQuery,
) -> Result<Vec<ScreenRow>> {
    filter.validate()?;
    let mut groups: BTreeMap<&str, Vec<&Bar>> = BTreeMap::new();
    for bar in bars {
        bar.validate()?;
        groups.entry(&bar.instrument).or_default().push(bar);
    }
    let mut matches = Vec::new();
    for (instrument, mut group) in groups {
        group.sort_unstable_by(|a, b| a.date.cmp(&b.date));
        ensure!(
            !group.windows(2).any(|p| p[0].date == p[1].date),
            "duplicate instrument and date"
        );
        let Some(last) = group.last() else { continue };
        // Compare in integer paise even if the displayed SMA is rounded.
        if filter.above_sma_20
            && close_sum(&group, 20).is_none_or(|total| i128::from(last.close_paise) * 20 <= total)
        {
            continue;
        }
        let Some(latest) = rows(group.iter().copied()).last() else {
            continue;
        };
        if filter.matches(&latest, last.volume) && query.matches(&group, &latest, last.volume) {
            matches.push(ScreenRow {
                instrument: instrument.to_owned(),
                volume: last.volume,
                latest,
            });
        }
    }
    Ok(matches)
}
