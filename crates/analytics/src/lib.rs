//! Offline historical arithmetic. No current quotes, remote calls, portfolio
//! orders or recommendations. Prices are in paise. Returns use percent; spreads use percentage points.
mod backtest;
mod comparison;
mod indicators;
mod query;
mod screen;

pub use backtest::{Backtest, BacktestConfig, EquityPoint, Side, Trade, backtest};
pub use comparison::{EndpointStatus, PeerReturn, PeriodComparison, PeriodReturn, compare_period};
pub use indicators::{Indicators, indicators};
pub use query::ScreenQuery;
pub use screen::{ScreenFilter, ScreenRow, screen, screen_query};

use anyhow::{Result, ensure};
use artha_domain::Bar;
use std::collections::VecDeque;

fn validate_series(bars: &[Bar]) -> Result<()> {
    for bar in bars {
        bar.validate()?;
    }
    for pair in bars.windows(2) {
        ensure!(
            pair[0].instrument == pair[1].instrument,
            "expected one instrument"
        );
        ensure!(
            pair[0].date < pair[1].date,
            "expected unique dates in ascending order"
        );
    }
    Ok(())
}

// Use integer sums for moving-average comparisons, including exact ties.
// There is deliberately no preallocation from a user-provided window length.
struct Window {
    period: usize,
    values: VecDeque<i64>,
    sum: i128,
}

impl Window {
    fn new(period: usize) -> Self {
        Self {
            period,
            values: VecDeque::new(),
            sum: 0,
        }
    }

    fn push(&mut self, value: i64) -> Option<i128> {
        if self.values.len() == self.period
            && let Some(old) = self.values.pop_front()
        {
            self.sum -= i128::from(old);
        }
        self.sum += i128::from(value);
        self.values.push_back(value);
        (self.values.len() == self.period).then_some(self.sum)
    }
}

pub mod strategies;

pub mod basket;
