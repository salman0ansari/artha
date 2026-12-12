//! Trend models. Every reported decision belongs to the completed observation,
//! including stop-like regimes; no daily high or low is treated as a fill.
use super::{Extreme, Model, Observation, Smooth, Window, compare, decide};
use std::collections::VecDeque;

pub(super) fn adx(period: usize, min_adx: u8) -> Model {
    let mut prior: Option<Observation> = None;
    let mut plus = Smooth::new(period, true);
    let mut minus = Smooth::new(period, true);
    let mut strength = Smooth::new(period, true);
    Box::new(move |bar| {
        let last = prior.replace(bar)?;
        let up = bar.high - last.high;
        let down = last.low - bar.low;
        let plus_dm = if up > down { up.max(0) } else { 0 };
        let minus_dm = if down > up { down.max(0) } else { 0 };
        let (p, m) = plus.push(plus_dm as f64).zip(minus.push(minus_dm as f64))?;
        // The common ATR denominator of +DI and -DI cancels in DX and
        // direction comparisons. Zero directional movement contributes zero.
        let dx = if p + m == 0.0 {
            0.0
        } else {
            100.0 * (p - m).abs() / (p + m)
        };
        let strong = !compare(strength.push(dx)?, f64::from(min_adx)).is_lt();
        let bias = compare(p, m);
        decide(strong && bias.is_gt(), !strong || bias.is_lt())
    })
}

pub(super) fn aroon(period: usize, threshold: u8) -> Model {
    let mut highs = Extreme::new(period + 1, true);
    let mut lows = Extreme::new(period + 1, false);
    Box::new(move |bar| {
        highs.push(bar.high).zip(lows.push(bar.low))?;
        // Up - Down = 100 * (index of most recent high - index of
        // most recent low) / period. The inclusive range has N+1 bars.
        let distance = highs.values[0].0 as i128 - lows.values[0].0 as i128;
        let limit = i128::from(threshold) * period as i128;
        decide(100 * distance >= limit, 100 * distance <= -limit)
    })
}

fn midpoint(period: usize) -> impl FnMut(Observation) -> Option<i128> {
    let mut high = Extreme::new(period, true);
    let mut low = Extreme::new(period, false);
    move |bar| {
        let (h, l) = high.push(bar.high).zip(low.push(bar.low))?;
        // Twice the midpoint, preserving half-paisa levels.
        Some(i128::from(h) + i128::from(l))
    }
}

pub(super) fn ichimoku(conversion: usize, base: usize, span: usize) -> Model {
    let mut short = midpoint(conversion);
    let mut middle = midpoint(base);
    let mut long = midpoint(span);
    let mut projected = VecDeque::new();
    Box::new(move |bar| {
        let ((a, b), c) = short(bar).zip(middle(bar)).zip(long(bar))?;
        // Both forward-projected spans are stored at 4x scale. The cloud
        // visible today was computed BASE bars ago, never BASE bars ahead.
        projected.push_back((a + b, 2 * c));
        if projected.len() <= base {
            return None;
        }
        let (span_a, span_b) = projected.pop_front()?;
        let close = 4 * i128::from(bar.close);
        decide(
            close > span_a.max(span_b) && a > b,
            close < span_a.min(span_b) || a < b,
        )
    })
}

pub(super) fn kama(period: usize, fast: usize, slow: usize) -> Model {
    let fast = 2.0 / (fast + 1) as f64;
    let slow = 2.0 / (slow + 1) as f64;
    let mut prices = Window::new(period);
    let mut changes = Window::new(period);
    let mut deviation = None;
    Box::new(move |bar| {
        let first = prices.values.front().copied();
        let last = prices.values.back().copied();
        let prior_sum = prices.sum;
        prices.push(bar.close);
        let last = last?;
        let change = bar.close - last;
        let path = changes.push(change.abs())?;
        let efficiency = if path == 0 {
            0.0
        } else {
            (bar.close - first?).unsigned_abs() as f64 / path as f64
        };
        let weight = (efficiency * (fast - slow) + slow).powi(2);
        // Seed with the mean of the initial N closes relative to close N.
        let previous = deviation.unwrap_or_else(|| {
            (prior_sum - i128::from(last) * period as i128) as f64 / period as f64
        });
        let delta = change as f64 - previous;
        deviation = Some(-(1.0 - weight) * delta);
        // KAMA change is weight * delta, and the weight is positive.
        decide(delta > 0.0, delta < 0.0)
    })
}

#[derive(Clone, Copy)]
struct Sar {
    rising: bool,
    extreme: i64,
    /// SAR minus the latest close.
    deviation: f64,
    acceleration_bps: u32,
}

pub(super) fn parabolic_sar(step_bps: u32, max_bps: u32) -> Model {
    let mut previous: Option<Observation> = None;
    let mut older = None;
    let mut state: Option<Sar> = None;
    Box::new(move |bar| {
        let last = previous.replace(bar)?;
        let old = older.replace(last);
        let Some(mut sar) = state else {
            let rising = bar.close > last.close;
            let high = bar.high.max(last.high);
            let low = bar.low.min(last.low);
            let stop = if rising { low } else { high };
            state = Some(Sar {
                rising,
                extreme: if rising { high } else { low },
                deviation: (stop - bar.close) as f64,
                acceleration_bps: step_bps,
            });
            return None;
        };
        let old = old?;
        let factor = f64::from(sar.acceleration_bps) / 10_000.0;
        let projected =
            sar.deviation + factor * ((sar.extreme - last.close) as f64 - sar.deviation);
        let (stop, reverses, extreme, reversal_stop) = if sar.rising {
            let stop = projected.min((last.low.min(old.low) - last.close) as f64);
            (
                stop,
                ((bar.low - last.close) as f64) < stop,
                bar.high > sar.extreme,
                sar.extreme.max(bar.high),
            )
        } else {
            let stop = projected.max((last.high.max(old.high) - last.close) as f64);
            (
                stop,
                ((bar.high - last.close) as f64) > stop,
                bar.low < sar.extreme,
                sar.extreme.min(bar.low),
            )
        };
        if reverses {
            sar.rising = !sar.rising;
            sar.acceleration_bps = step_bps;
            sar.extreme = if sar.rising { bar.high } else { bar.low };
            sar.deviation = (reversal_stop - bar.close) as f64;
        } else {
            sar.deviation = stop - (bar.close - last.close) as f64;
            if extreme {
                sar.extreme = if sar.rising { bar.high } else { bar.low };
                sar.acceleration_bps = (sar.acceleration_bps + step_bps).min(max_bps);
            }
        }
        state = Some(sar);
        decide(sar.rising, !sar.rising)
    })
}

/// Equally spaced observation index, not elapsed wall time. Compute the
/// centered numerator in exact integer units and convert only for R².
pub(super) fn regression(period: usize, min_r2_bps: u32) -> Model {
    let n = period as i128;
    let xx = n * (n * n - 1) / 3; // sum of squares of 2*i-(n-1)
    let mut prices = Window::new(period);
    Box::new(move |bar| {
        let sum = prices.push(bar.close)?;
        let mut xy = 0_i128;
        let mut yy = 0.0;
        for (i, &price) in prices.values.iter().enumerate() {
            let y = i128::from(price) * n - sum;
            xy += (2 * i as i128 - (n - 1)) * y;
            yy += (y as f64).powi(2);
        }
        let strong = yy > 0.0
            && !compare(
                (xy as f64).powi(2) * 10_000.0,
                f64::from(min_r2_bps) * xx as f64 * yy,
            )
            .is_lt();
        decide(strong && xy > 0, !strong || xy <= 0)
    })
}
