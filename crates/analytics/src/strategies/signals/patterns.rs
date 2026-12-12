//! Completed daily ranges and real bodies. A breakout or reversal is not
//! executable on the candle that established it.
use super::{Model, Observation, compare, crossover, decide};
use std::collections::VecDeque;

pub(super) fn pivot_breakout(level: u8) -> Model {
    let mut prior: Option<Observation> = None;
    Box::new(move |bar| {
        let last = prior.replace(bar)?;
        // Work in thirds: P=(high+low+close)/3; no fractional rounding.
        let h = i128::from(last.high);
        let l = i128::from(last.low);
        let p = h + l + i128::from(last.close);
        let (resistance, support) = match level {
            1 => (2 * p - 3 * l, 2 * p - 3 * h),
            2 => (p + 3 * (h - l), p - 3 * (h - l)),
            _ => (3 * h + 2 * (p - 3 * l), 3 * l - 2 * (3 * h - p)),
        };
        let close = 3 * i128::from(bar.close);
        decide(close > resistance, close < support)
    })
}

pub(super) fn inside_bar(expiry: usize) -> Model {
    let mut prior: Option<Observation> = None;
    let mut active = None;
    Box::new(move |bar| {
        let last = prior.replace(bar)?;
        if let Some((low, high, remaining)) = active.take() {
            let decision = decide(bar.close > high, bar.close < low);
            if decision.is_none() && remaining > 1 {
                active = Some((low, high, remaining - 1));
            }
            return decision;
        }
        if bar.high < last.high && bar.low > last.low {
            active = Some((last.low, last.high, expiry));
        }
        None
    })
}

pub(super) fn engulfing() -> Model {
    let mut prior: Option<Observation> = None;
    Box::new(move |bar| {
        let last = prior.replace(bar)?;
        decide(
            last.open > last.close && bar.open < last.close && bar.close > last.open,
            last.open < last.close && bar.open > last.close && bar.close < last.open,
        )
    })
}

pub(super) fn gap_reversal(gap_bps: u32) -> Model {
    let mut prior = None;
    Box::new(move |bar| {
        let last = prior.replace(bar.close)?;
        let gap = i128::from(bar.open - last) * 10_000;
        let threshold = i128::from(last) * i128::from(gap_bps);
        decide(
            gap <= -threshold && bar.close >= last,
            gap >= threshold && bar.close <= last,
        )
    })
}

// Symmetric four-observation weights 1:2:2:1. Keep integer sums for the
// numerator (close-open) and denominator (high-low) until the final ratio.
pub(super) fn relative_vigor(period: usize) -> Model {
    let mut bars = VecDeque::new();
    let mut ratios = VecDeque::new();
    let mut components = VecDeque::new();
    let mut total = (0_i128, 0_i128);
    let mut prior = None;
    Box::new(move |bar| {
        bars.push_back((
            i128::from(bar.close - bar.open),
            i128::from(bar.high - bar.low),
        ));
        if bars.len() > 4 {
            bars.pop_front();
        }
        if bars.len() < 4 {
            return None;
        }
        let (a, b) = bars
            .iter()
            .zip([1, 2, 2, 1])
            .fold((0, 0), |(a, b), (&(x, y), w)| (a + x * w, b + y * w));
        components.push_back((a, b));
        total.0 += a;
        total.1 += b;
        if components.len() > period {
            let (old_a, old_b) = components.pop_front()?;
            total.0 -= old_a;
            total.1 -= old_b;
        }
        if components.len() < period {
            return None;
        }
        if total.1 == 0 {
            ratios.clear();
            prior = None;
            return None;
        }
        let index = total.0 as f64 / total.1 as f64;
        ratios.push_back(index);
        if ratios.len() > 4 {
            ratios.pop_front();
        }
        if ratios.len() < 4 {
            return None;
        }
        let signal = (ratios[0] + 2.0 * ratios[1] + 2.0 * ratios[2] + ratios[3]) / 6.0;
        crossover(&mut prior, compare(index, signal))
    })
}
