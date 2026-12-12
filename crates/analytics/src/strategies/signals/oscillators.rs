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
