//! Volume-based indicators. Volumes may use any positive, consistent unit.
//! Money-flow scores are dimensionless indicators, not cash balances.
use super::{Model, compare, crossover, decide, oscillators::typical};
use std::{cmp::Ordering, collections::VecDeque};

/// Separate positive and negative flow before summing. Re-sum bounded
/// windows rather than subtracting an aged giant outlier from a float.
fn flow(period: usize) -> impl FnMut(f64) -> Option<(f64, f64)> {
    let mut values = VecDeque::new();
    move |value| {
        values.push_back(value);
        if values.len() > period {
            values.pop_front();
        }
        if values.len() < period {
            return None;
        }
        let (positive, negative) =
            values.iter().fold(
                (0.0, 0.0),
                |(p, m), &x| {
                    if x > 0.0 { (p + x, m) } else { (p, m - x) }
                },
            );
        Some((positive, negative))
    }
}

pub(super) fn mfi(period: usize, oversold: u8, overbought: u8) -> Model {
    let mut prior = None;
    let mut flows = flow(period);
    Box::new(move |bar| {
        let price = typical(bar);
        let last = prior.replace(price)?;
        let direction = (price - last).signum();
        let (up, down) = flows(direction as f64 * price as f64 * bar.volume as f64)?;
        if up + down == 0.0 {
            return None;
        }
        let index = 100.0 * up / (up + down);
        decide(
            !compare(index, f64::from(oversold)).is_gt(),
            !compare(index, f64::from(overbought)).is_lt(),
        )
    })
}

pub(super) fn obv(period: usize) -> Model {
    let mut previous = None;
    let mut changes = VecDeque::new();
    let mut sum = 0_i128;
    Box::new(move |bar| {
        let prior = previous.replace(bar.close)?;
        let signed = i128::from((bar.close - prior).signum()) * i128::from(bar.volume);
        changes.push_back((prior, signed));
        sum += signed;
        if changes.len() > period {
            sum -= changes.pop_front()?.1;
        }
        if changes.len() < period {
            return None;
        }
        let first = changes.front()?.0;
        decide(bar.close > first && sum > 0, bar.close < first || sum < 0)
    })
}

// price_delta * volume fits u128. The sum of up to 4,096 products can be
// wider, so keep a separate high word. This preserves exact VWMA ties at
// extreme scales without storing an imprecise floating-point price.
#[derive(Default, PartialEq, Eq, PartialOrd, Ord)]
struct Wide {
    high: u16,
    low: u128,
}

impl Wide {
    fn add(&mut self, term: u128) {
        let (low, carry) = self.low.overflowing_add(term);
        self.high += u16::from(carry);
        self.low = low;
    }
}

fn versus_vwma(prices: &VecDeque<(i64, u64)>, current: i64) -> Option<Ordering> {
    let mut positive = Wide::default();
    let mut negative = Wide::default();
    let mut seen = false;
    for &(p, volume) in prices {
        seen |= volume > 0;
        let magnitude = u128::from(current.abs_diff(p)) * u128::from(volume);
        if current >= p {
            positive.add(magnitude);
        } else {
            negative.add(magnitude);
        }
    }
    seen.then(|| positive.cmp(&negative))
}

pub(super) fn vwma(period: usize) -> Model {
    let mut prices = VecDeque::new();
    let mut previous = None;
    Box::new(move |bar| {
        prices.push_back((bar.close, bar.volume));
        if prices.len() > period {
            prices.pop_front();
        }
        if prices.len() < period {
            return None;
        }
        let Some(order) = versus_vwma(&prices, bar.close) else {
            // Do not invent a crossover across a zero-volume window.
            previous = None;
            return None;
        };
        crossover(&mut previous, order)
    })
}

pub(super) fn cmf(period: usize, threshold_bps: u32) -> Model {
    let mut flows = flow(period);
    let mut volume = VecDeque::new();
    let mut total = 0_u128;
    Box::new(move |bar| {
        let range = bar.high - bar.low;
        let location = (bar.close - bar.low) - (bar.high - bar.close);
        let value = if range == 0 {
            0.0
        } else {
            location as f64 / range as f64 * bar.volume as f64
        };
        volume.push_back(bar.volume);
        total += u128::from(bar.volume);
        if volume.len() > period {
            total -= u128::from(volume.pop_front()?);
        }
        let (up, down) = flows(value)?;
        if total == 0 {
            return None;
        }
        let limit = f64::from(threshold_bps) * total as f64 / 10_000.0;
        decide(
            compare(up, down + limit).is_gt(),
            compare(down, up + limit).is_gt(),
        )
    })
}

pub(super) fn force_index(period: usize) -> Model {
    let mut previous = None;
    let mut average = super::Smooth::new(period, false);
    Box::new(move |bar| {
        let change = bar.close - previous.replace(bar.close)?;
        let force = average.push(change as f64 * bar.volume as f64)?;
        decide(force > 0.0, force < 0.0)
    })
}

pub(super) fn ease_of_movement(period: usize) -> Model {
    let mut previous = None;
    let mut flows = flow(period);
    let mut consecutive = 0_usize;
    Box::new(move |bar| {
        let midpoint = i128::from(bar.high) + i128::from(bar.low);
        let change = midpoint - previous.replace(midpoint)?;
        if bar.volume == 0 {
            // The denominator is unavailable. Require an entire fresh
            // window before emitting another signal.
            consecutive = 0;
            return None;
        }
        consecutive += 1;
        let value = change as f64 * (bar.high - bar.low) as f64 / bar.volume as f64;
        let (up, down) = flows(value)?;
        if consecutive < period {
            return None;
        }
        // Common shape and volume multipliers cancel against zero.
        let direction = compare(up, down);
        decide(direction.is_gt(), direction.is_lt())
    })
}
