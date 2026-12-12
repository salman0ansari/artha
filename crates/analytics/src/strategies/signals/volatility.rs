use super::{Deviation, Extreme, Model, Observation, Window, atr, compare, decide};
use std::collections::VecDeque;

pub(super) fn vortex(period: usize, min_spread_bps: u32) -> Model {
    let mut prior: Option<Observation> = None;
    let mut plus = Window::new(period);
    let mut minus = Window::new(period);
    let mut ranges = Window::new(period);
    Box::new(move |bar| {
        let last = prior.replace(bar)?;
        let tr = bar.high.max(last.close) - bar.low.min(last.close);
        let ((p, m), r) = plus
            .push((bar.high - last.low).abs())
            .zip(minus.push((bar.low - last.high).abs()))
            .zip(ranges.push(tr))?;
        if r == 0 {
            return None;
        }
        let spread = (p - m) * 10_000;
        let threshold = r * i128::from(min_spread_bps);
        decide(spread > threshold, spread < -threshold)
    })
}

pub(super) fn chandelier(period: usize, multiplier_bps: u32) -> Model {
    let mut range = atr(period);
    let mut highs = Extreme::new(period, true);
    let mut prior: Option<(i64, i64, f64)> = None;
    Box::new(move |bar| {
        let (volatility, highest) = range(bar).zip(highs.push(bar.high))?;
        let mut stop =
            (highest - bar.close) as f64 - volatility * f64::from(multiplier_bps) / 10_000.0;
        let signal = prior.and_then(|(high, close, previous)| {
            // Compare today's completed close with yesterday's trailing
            // stop first; then tighten it for the next observation.
            let old = previous - (bar.close - close) as f64;
            let exit = old > 0.0;
            if !exit {
                stop = stop.max(old);
            }
            decide(!exit && bar.close > high, exit)
        });
        prior = Some((highest, bar.close, stop));
        signal
    })
}

pub(super) fn squeeze(period: usize, width_bps: u32, multiplier_bps: u32) -> Model {
    let mut closes = Window::new(period);
    let mut center = Deviation::new(period);
    let mut range = atr(period);
    let mut last = None;
    let mut prior_squeeze = None;
    Box::new(move |bar| {
        let change = bar.close - last.replace(bar.close).unwrap_or(bar.close);
        let ((sum, ema), atr) = closes
            .push(bar.close)
            .zip(center.push(bar.close, change))
            .zip(range(bar))?;
        // Both bands are measured relative to the current close. The
        // Bollinger center (SMA) is not generally the Keltner center (EMA).
        let n = period as i128;
        let sma = (sum - i128::from(bar.close) * n) as f64 / period as f64;
        let variance = closes
            .values
            .iter()
            .map(|&x| ((i128::from(x) * n - sum) as f64 / period as f64).powi(2))
            .sum::<f64>()
            / period as f64;
        let channel = atr * f64::from(multiplier_bps) / 10_000.0;
        let envelope = variance.sqrt() * f64::from(width_bps) / 10_000.0;
        let inside = compare((sma - ema).abs() + envelope, channel).is_lt();
        let was_inside = prior_squeeze.replace(inside)?;
        decide(
            was_inside && !inside && compare(-ema, channel).is_gt(),
            ema > 0.0,
        )
    })
}

pub(super) fn ulcer_trend(period: usize, max_rms_bps: u32) -> Model {
    let mut highs = Extreme::new(period, true);
    let mut prices = Window::new(period);
    let mut squares = VecDeque::new();
    Box::new(move |bar| {
        let (peak, sum) = highs.push(bar.close).zip(prices.push(bar.close))?;
        let drawdown_bps = 10_000.0 * (peak - bar.close) as f64 / peak as f64;
        squares.push_back(drawdown_bps.powi(2));
        if squares.len() > period {
            squares.pop_front();
        }
        if squares.len() < period {
            return None;
        }
        let limit = period as f64 * f64::from(max_rms_bps).powi(2);
        let adverse = compare(squares.iter().sum(), limit).is_gt();
        let above = i128::from(bar.close) * period as i128 > sum;
        decide(above && !adverse, !above || adverse)
    })
}
