//! Unit-neutral signal adapter. Actual position units, fills and settlement
//! belong to each market's own execution engine.
use super::{
    Strategy,
    signals::{Observation, model},
};
use crate::Side;
use anyhow::{Result, ensure};
use artha_domain::validate_date;

/// A completed daily observation in one exact, constant price/volume scale.
/// A caller must independently verify instrument, quote and data permissions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PriceCandle {
    pub date: String,
    pub open: i64,
    pub high: i64,
    pub low: i64,
    pub close: i64,
    pub volume: Option<u64>,
}

/// Index i is an unfiltered **close** decision, not a trade. Only act on a
/// buy when flat, a sell when long, and no earlier than open i+1. A final
/// decision has no observed execution. Require the same warm-up as replay.
pub fn daily_signals(bars: &[PriceCandle], strategy: Strategy) -> Result<Vec<Option<Side>>> {
    let required = strategy.minimum_bars()?;
    ensure!(
        bars.len() >= required,
        "{} needs at least {required} observed bars for a signal and next open",
        strategy.name()
    );
    let mut prior = None;
    let mut next = model(strategy);
    let mut signals = Vec::with_capacity(bars.len());
    for bar in bars {
        validate_date(&bar.date)?;
        ensure!(
            prior.is_none_or(|date| date < &bar.date),
            "expected unique dates in ascending order"
        );
        prior = Some(&bar.date);
        ensure!(
            bar.low > 0
                && bar.low <= bar.open.min(bar.close)
                && bar.open.max(bar.close) <= bar.high,
            "prices must be positive and open and close must be within low and high"
        );
        ensure!(
            !strategy.requires_volume() || bar.volume.is_some(),
            "{} requires observed volume on every bar",
            strategy.name()
        );
        signals.push(next(Observation {
            open: bar.open,
            high: bar.high,
            low: bar.low,
            close: bar.close,
            // A volume-based rule can never reach this fallback.
            volume: bar.volume.unwrap_or_default(),
        }));
    }
    Ok(signals)
}
