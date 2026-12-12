use super::{Model, Observation, Window, compare, decide};
use std::collections::VecDeque;

/// Three times typical price; ratios cancel the constant.
pub(super) fn typical(bar: Observation) -> i128 {
    i128::from(bar.high) + i128::from(bar.low) + i128::from(bar.close)
}

pub(super) fn cci(period: usize, threshold: u16) -> Model {
    let n = period as i128;
    let mut prices = VecDeque::new();
    let mut sum = 0_i128;
    Box::new(move |bar| {
        let price = typical(bar);
        prices.push_back(price);
        sum += price;
        if prices.len() > period {
            sum -= prices.pop_front()?;
        }
        if prices.len() < period {
            return None;
        }
        let deviation = price * n - sum;
        let absolute = prices.iter().map(|&x| (x * n - sum).abs()).sum::<i128>();
        if absolute == 0 {
            return None;
        }
        // CCI=(TP-mean)/(0.015*mean_abs_deviation). Factors of three
        // and n cancel. All terms fit i128 under MAX_PERIOD.
        decide(
            200 * n * deviation <= -3 * i128::from(threshold) * absolute,
            deviation >= 0,
        )
    })
}

fn pressure(period: usize) -> impl FnMut(i64, i64) -> Option<f64> {
    let mut bp = Window::new(period);
    let mut tr = Window::new(period);
    move |buying, range| {
        let (a, b) = bp.push(buying).zip(tr.push(range))?;
        (b > 0).then(|| a as f64 / b as f64)
    }
}

pub(super) fn ultimate_oscillator(
    short: usize,
    medium: usize,
    long: usize,
    oversold: u8,
    overbought: u8,
) -> Model {
    let mut fast = pressure(short);
    let mut middle = pressure(medium);
    let mut slow = pressure(long);
    let mut prior = None;
    Box::new(move |bar| {
        let last = prior.replace(bar.close)?;
        let low = bar.low.min(last);
        let bp = bar.close - low;
        let tr = bar.high.max(last) - low;
        let ((a, b), c) = fast(bp, tr).zip(middle(bp, tr)).zip(slow(bp, tr))?;
        let oscillator = 100.0 * (4.0 * a + 2.0 * b + c) / 7.0;
        decide(
            !compare(oscillator, f64::from(oversold)).is_gt(),
            !compare(oscillator, f64::from(overbought)).is_lt(),
        )
    })
}

pub(super) fn rsi(period: usize) -> impl FnMut(i64) -> Option<f64> {
    let mut gains = super::Smooth::new(period, true);
    let mut losses = super::Smooth::new(period, true);
    move |change| {
        let delta = change as f64;
        let (up, down) = gains
            .push(delta.max(0.0))
            .zip(losses.push((-delta).max(0.0)))?;
        (up + down > 0.0).then(|| 100.0 * up / (up + down))
    }
}

pub(super) fn connors_rsi(
    price_period: usize,
    streak_period: usize,
    rank_period: usize,
    oversold: u8,
    overbought: u8,
) -> Model {
    let mut price_rsi = rsi(price_period);
    let mut streak_rsi = rsi(streak_period);
    let mut last = None;
    let mut streak = 0_i64;
    let mut returns = VecDeque::new();
    Box::new(move |bar| {
        let prior = last.replace(bar.close)?;
        let change = bar.close - prior;
        let old_streak = streak;
        streak = match change.signum() {
            1 => streak.max(0) + 1,
            -1 => streak.min(0) - 1,
            _ => 0,
        };
        let components = price_rsi(change).zip(streak_rsi(streak - old_streak));
        // Rank today's signed return against the previous N returns, never
        // against itself. Exact products fit i128 for positive i64 prices.
        let rank = if returns.len() == rank_period {
            let lower = returns
                .iter()
                .filter(|&&(movement, base)| {
                    i128::from(movement) * i128::from(prior) < i128::from(change) * i128::from(base)
                })
                .count();
            returns.pop_front();
            Some(100.0 * lower as f64 / rank_period as f64)
        } else {
            None
        };
        returns.push_back((change, prior));
        let ((level, run), rank) = components.zip(rank)?;
        let composite = (level + run + rank) / 3.0;
        decide(
            !compare(composite, f64::from(oversold)).is_gt(),
            !compare(composite, f64::from(overbought)).is_lt(),
        )
    })
}

pub(super) fn fisher(period: usize, threshold_milli: u32) -> Model {
    let mut medians = VecDeque::new();
    let mut normalized = 0.0;
    let mut prior = None;
    let threshold = f64::from(threshold_milli) / 1_000.0;
    Box::new(move |bar| {
        let price = i128::from(bar.high) + i128::from(bar.low);
        medians.push_back(price);
        if medians.len() > period {
            medians.pop_front();
        }
        if medians.len() < period {
            return None;
        }
        let low = *medians.iter().min()?;
        let high = *medians.iter().max()?;
        if high == low {
            normalized = 0.0;
            prior = None;
            return None;
        }
        let position = (2 * price - low - high) as f64 / (high - low) as f64;
        normalized = (0.33 * position + 0.67 * normalized).clamp(-0.999, 0.999);
        let value = normalized.atanh() + 0.5 * prior.unwrap_or(0.0);
        let previous = prior.replace(value)?;
        decide(
            previous <= -threshold && value > previous,
            previous >= threshold && value < previous,
        )
    })
}
