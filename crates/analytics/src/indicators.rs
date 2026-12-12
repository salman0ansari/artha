use crate::{Window, validate_series};
use anyhow::Result;
use artha_domain::Bar;
use serde::Serialize;

/// A row corresponds to the close of one *observed* session. Missing history,
/// unobserved signals and undefined RSI are None, serialized as JSON null.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Indicators {
    pub date: String,
    pub close_paise: i64,
    pub return_1_pct: Option<f64>,
    pub return_5_pct: Option<f64>,
    pub return_20_pct: Option<f64>,
    pub sma_20_paise: Option<f64>,
    pub sma_50_paise: Option<f64>,
    pub ema_20_paise: Option<f64>,
    pub rsi_14: Option<f64>,
    pub macd_paise: Option<f64>,
    pub signal_paise: Option<f64>,
    pub histogram_paise: Option<f64>,
}

/// Compute an aligned series in one forward pass. Empty history gives no rows.
/// Instruments may not be mixed, and dates must be strictly increasing.
pub fn indicators(bars: &[Bar]) -> Result<Vec<Indicators>> {
    validate_series(bars)?;
    Ok(rows(bars.iter()).collect())
}

// First n observations seed an arithmetic mean. Wilder smoothing uses
// alpha = 1 / n; the usual EMA uses alpha = 2 / (n + 1).
pub(super) struct Smooth {
    period: usize,
    alpha: f64,
    remaining: usize,
    value: f64,
}

impl Smooth {
    pub(super) fn new(period: usize, wilder: bool) -> Self {
        Self {
            period,
            remaining: period,
            value: 0.0,
            alpha: if wilder {
                1.0 / period as f64
            } else {
                2.0 / (period + 1) as f64
            },
        }
    }

    pub(super) fn push(&mut self, observation: f64) -> Option<f64> {
        if self.remaining == 0 {
            self.value += self.alpha * (observation - self.value);
        } else {
            self.value += observation;
            self.remaining -= 1;
            if self.remaining > 0 {
                return None;
            }
            self.value /= self.period as f64;
        }
        Some(self.value)
    }
}

// For MACD, track EMA(t) - close(t) instead of subtracting two large
// floating-point prices. Seed the deviation in integer paise. After that,
// d(t) = (1 - alpha) * (d(t-1) - change(t)). This preserves tiny changes
// both near the edge of i64 and after a very large price discontinuity.
pub(super) struct Deviation {
    period: usize,
    remaining: usize,
    sum: i128,
    value: f64,
}

impl Deviation {
    pub(super) fn new(period: usize) -> Self {
        Self {
            period,
            remaining: period,
            sum: 0,
            value: 0.0,
        }
    }

    pub(super) fn push(&mut self, price: i64, change: i64) -> Option<f64> {
        if self.remaining > 0 {
            self.sum += i128::from(price);
            self.remaining -= 1;
            if self.remaining > 0 {
                return None;
            }
            self.value =
                (self.sum - i128::from(price) * self.period as i128) as f64 / self.period as f64;
        } else {
            self.value =
                (self.value - change as f64) * (self.period - 1) as f64 / (self.period + 1) as f64;
        }
        Some(self.value)
    }
}

pub(super) fn rows<'a>(bars: impl Iterator<Item = &'a Bar>) -> impl Iterator<Item = Indicators> {
    let mut history = Window::new(20);
    let mut longer = Window::new(50);
    let mut ema = Smooth::new(20, false);
    let mut gains = Smooth::new(14, true);
    let mut losses = Smooth::new(14, true);
    let mut fast = Deviation::new(12);
    let mut slow = Deviation::new(26);
    let mut signal = Smooth::new(9, false);
    bars.map(move |bar| {
        let price = bar.close_paise;
        let previous = |n: usize| history.values.iter().rev().nth(n - 1).copied();
        let change = |n| previous(n).map(|base| 100.0 * (price - base) as f64 / base as f64);
        let return_1_pct = change(1);
        let return_5_pct = change(5);
        let return_20_pct = change(20);
        let rsi_14 = previous(1).and_then(|last| {
            let delta = (price - last) as f64;
            let gain = gains.push(delta.max(0.0));
            let loss = losses.push((-delta).max(0.0));
            let (up, down) = gain.zip(loss)?;
            // A completely flat seed has no defined gain/loss ratio.
            (up + down > 0.0).then(|| (100.0 * up / (up + down)).clamp(0.0, 100.0))
        });
        let delta = price - previous(1).unwrap_or(price);
        let macd_paise = fast
            .push(price, delta)
            .zip(slow.push(price, delta))
            .map(|(a, b)| a - b);
        let signal_paise = macd_paise.and_then(|value| signal.push(value));
        Indicators {
            date: bar.date.clone(),
            close_paise: price,
            return_1_pct,
            return_5_pct,
            return_20_pct,
            sma_20_paise: history.push(price).map(|v| v as f64 / 20.0),
            sma_50_paise: longer.push(price).map(|v| v as f64 / 50.0),
            ema_20_paise: ema.push(price as f64),
            rsi_14,
            macd_paise,
            signal_paise,
            histogram_paise: macd_paise.zip(signal_paise).map(|(m, s)| m - s),
        }
    })
}
