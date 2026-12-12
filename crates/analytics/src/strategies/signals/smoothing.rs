use super::super::hull_smoothing;
use super::{Deviation, Model, Window, compare, decide};
use std::collections::VecDeque;

// A linearly weighted mean relative to the current close. Weights increase
// from 1 on the oldest observation to N on the newest.
fn weighted(window: &Window, close: i64) -> f64 {
    let sum = window
        .values
        .iter()
        .enumerate()
        .map(|(i, &p)| (i + 1) as i128 * i128::from(p - close))
        .sum::<i128>();
    2.0 * sum as f64 / (window.period * (window.period + 1)) as f64
}

pub(super) fn hull(period: usize) -> Model {
    let smoothing = hull_smoothing(period);
    let mut fast = Window::new(period / 2);
    let mut slow = Window::new(period);
    let mut history = VecDeque::new();
    let mut prior = None;
    Box::new(move |bar| {
        fast.push(bar.close).zip(slow.push(bar.close))?;
        let raw = 2.0 * weighted(&fast, bar.close) - weighted(&slow, bar.close);
        history.push_back((bar.close, raw));
        if history.len() > smoothing {
            history.pop_front();
        }
        if history.len() < smoothing {
            return None;
        }
        let sum = history
            .iter()
            .enumerate()
            .map(|(i, &(price, d))| (i + 1) as f64 * ((price - bar.close) as f64 + d))
            .sum::<f64>();
        let average = 2.0 * sum / (smoothing * (smoothing + 1)) as f64;
        let (close, previous) = prior.replace((bar.close, average))?;
        let direction = compare(average, previous - (bar.close - close) as f64);
        decide(direction.is_gt(), direction.is_lt())
    })
}

/// Apply an EMA to another moving series, keeping every seed and update in
/// deviations from the current close. The caller passes the true price
/// change and the inner series' deviation at the new observation.
fn nested_ema(period: usize) -> impl FnMut(i64, f64) -> Option<f64> {
    let mut count = 0;
    let mut value = 0.0;
    move |change, observation| {
        if count < period {
            value += observation - count as f64 * change as f64;
            count += 1;
            if count != period {
                return None;
            }
            value /= period as f64;
        } else {
            let previous = value - change as f64;
            value = previous + 2.0 * (observation - previous) / (period + 1) as f64;
        }
        Some(value)
    }
}

pub(super) fn trix(period: usize) -> Model {
    let mut first = Deviation::new(period);
    let mut second = nested_ema(period);
    let mut third = nested_ema(period);
    let mut last = None;
    let mut previous = None;
    Box::new(move |bar| {
        let change = bar.close - last.replace(bar.close).unwrap_or(bar.close);
        let one = first.push(bar.close, change)?;
        let two = second(change, one)?;
        let three = third(change, two)?;
        // Prices and EMA levels are strictly positive. The sign of TRIX
        // therefore equals the sign of the change of the triple EMA.
        let prior = previous.replace(three)?;
        let direction = compare(three, prior - change as f64);
        decide(direction.is_gt(), direction.is_lt())
    })
}

pub(super) fn coppock(short: usize, long: usize, smoothing: usize) -> Model {
    let mut prices = VecDeque::new();
    let mut momentum = VecDeque::new();
    Box::new(move |bar| {
        prices.push_back(bar.close);
        if prices.len() <= long {
            return None;
        }
        let early = prices.pop_front()?;
        let recent = prices[long - short - 1];
        let roc = |base: i64| (bar.close - base) as f64 / base as f64;
        momentum.push_back(roc(recent) + roc(early));
        if momentum.len() > smoothing {
            momentum.pop_front();
        }
        if momentum.len() < smoothing {
            return None;
        }
        let (up, down) = momentum
            .iter()
            .enumerate()
            .fold((0.0, 0.0), |(up, down), (i, &x)| {
                let value = (i + 1) as f64 * x;
                if value > 0.0 {
                    (up + value, down)
                } else {
                    (up, down - value)
                }
            });
        let direction = compare(up, down);
        decide(direction.is_gt(), direction.is_lt())
    })
}
