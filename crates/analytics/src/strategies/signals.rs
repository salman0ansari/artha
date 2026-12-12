//! Each model sees exactly one completed observation at a time. It cannot
//! inspect the next open or the rest of the history, including its length.
mod oscillators;
mod patterns;
mod smoothing;
mod trend;
mod volatility;
mod volume;

use super::Strategy;
use crate::{
    Side, Window,
    indicators::{Deviation, Smooth},
};
use std::{cmp::Ordering, collections::VecDeque};

#[derive(Clone, Copy, Debug)]
pub(super) struct Observation {
    pub open: i64,
    pub high: i64,
    pub low: i64,
    pub close: i64,
    pub volume: u64,
}

type Model = Box<dyn FnMut(Observation) -> Option<Side>>;

fn decide(buy: bool, sell: bool) -> Option<Side> {
    if buy {
        Some(Side::Buy)
    } else if sell {
        Some(Side::Sell)
    } else {
        None
    }
}

fn crossover(previous: &mut Option<Ordering>, now: Ordering) -> Option<Side> {
    let last = previous.replace(now)?;
    decide(!last.is_gt() && now.is_gt(), !last.is_lt() && now.is_lt())
}

// Suppress round-off near a tie in smoothed values. Price-sensitive
// comparisons use deviations, not two nearly equal absolute prices.
fn compare(a: f64, b: f64) -> Ordering {
    if (a - b).abs() <= 16.0 * f64::EPSILON * a.abs().max(b.abs()) {
        Ordering::Equal
    } else if a < b {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// Monotone queue. Most recent occurrence wins ties. Index never exceeds
/// the length of the strictly ordered date series.
struct Extreme {
    period: usize,
    highest: bool,
    seen: usize,
    values: VecDeque<(usize, i64)>,
}

impl Extreme {
    fn new(period: usize, highest: bool) -> Self {
        Self {
            period,
            highest,
            seen: 0,
            values: VecDeque::new(),
        }
    }

    fn push(&mut self, price: i64) -> Option<i64> {
        let i = self.seen;
        self.seen += 1;
        while self
            .values
            .front()
            .is_some_and(|(j, _)| i - j >= self.period)
        {
            self.values.pop_front();
        }
        while self.values.back().is_some_and(|(_, p)| {
            if self.highest {
                price >= *p
            } else {
                price <= *p
            }
        }) {
            self.values.pop_back();
        }
        self.values.push_back((i, price));
        (self.seen >= self.period).then(|| self.values[0].1)
    }
}

/// Mean-seeded fast and slow EMA deviations. Use the integer close change
/// before conversion to preserve a one-paisa change even near i64::MAX.
fn ema_pair(fast: usize, slow: usize) -> impl FnMut(i64) -> Option<(f64, f64)> {
    let mut short = Deviation::new(fast);
    let mut long = Deviation::new(slow);
    let mut prior = None;
    move |price| {
        let change = price - prior.replace(price).unwrap_or(price);
        short.push(price, change).zip(long.push(price, change))
    }
}

fn atr(period: usize) -> impl FnMut(Observation) -> Option<f64> {
    let mut smooth = Smooth::new(period, true);
    let mut prior = None;
    move |bar| {
        let last = prior.replace(bar.close).unwrap_or(bar.close);
        let range = bar.high.max(last) - bar.low.min(last);
        smooth.push(range as f64)
    }
}

// Distances to the mean multiplied by N remain exact in i128 for all
// allowed periods. Centering before converting avoids E[x²] - E[x]² loss.
fn below_band(window: &Window, distance: i128, width_bps: u32) -> bool {
    let n = window.period as i128;
    let sum_squares = window
        .values
        .iter()
        .map(|&x| ((i128::from(x) * n - window.sum) as f64).powi(2))
        .sum::<f64>();
    let observed = (distance as f64).powi(2) * n as f64 * 100_000_000.0;
    let threshold = sum_squares * f64::from(width_bps).powi(2);
    compare(observed, threshold).is_gt()
}

fn supertrend(period: usize, multiplier_bps: u32) -> Model {
    let mut range = atr(period);
    let mut bands: Option<(i64, f64, f64, bool)> = None;
    Box::new(move |bar| {
        let width = range(bar)? * f64::from(multiplier_bps) / 10_000.0;
        // Carry bands relative to close to avoid precision loss on large inputs.
        let midpoint = ((bar.high - bar.close) - (bar.close - bar.low)) as f64 / 2.0;
        let (mut lower, mut upper) = (midpoint - width, midpoint + width);
        let Some((last, old_lower, old_upper, rising)) = bands else {
            bands = Some((bar.close, lower, upper, false));
            return None;
        };
        let change = (bar.close - last) as f64;
        if old_lower <= 0.0 {
            lower = lower.max(old_lower - change);
        }
        if old_upper >= 0.0 {
            upper = upper.min(old_upper - change);
        }
        let rising = if rising { lower <= 0.0 } else { upper < 0.0 };
        bands = Some((bar.close, lower, upper, rising));
        decide(rising, !rising)
    })
}

pub(super) fn model(strategy: Strategy) -> Model {
    match strategy {
        Strategy::Adx { period, min_adx } => trend::adx(period, min_adx),
        Strategy::Aroon { period, threshold } => trend::aroon(period, threshold),
        Strategy::Ichimoku {
            conversion,
            base,
            span,
        } => trend::ichimoku(conversion, base, span),
        Strategy::Cci { period, threshold } => oscillators::cci(period, threshold),
        Strategy::Mfi {
            period,
            oversold,
            overbought,
        } => volume::mfi(period, oversold, overbought),
        Strategy::Obv { period } => volume::obv(period),
        Strategy::Vwma { period } => volume::vwma(period),
        Strategy::Cmf {
            period,
            threshold_bps,
        } => volume::cmf(period, threshold_bps),
        Strategy::Kama { period, fast, slow } => trend::kama(period, fast, slow),
        Strategy::ParabolicSar { step_bps, max_bps } => trend::parabolic_sar(step_bps, max_bps),
        Strategy::Regression { period, min_r2_bps } => trend::regression(period, min_r2_bps),
        Strategy::UltimateOscillator {
            short,
            medium,
            long,
            oversold,
            overbought,
        } => oscillators::ultimate_oscillator(short, medium, long, oversold, overbought),
        Strategy::Vortex {
            period,
            min_spread_bps,
        } => volatility::vortex(period, min_spread_bps),
        Strategy::Chandelier {
            period,
            multiplier_bps,
        } => volatility::chandelier(period, multiplier_bps),
        Strategy::Squeeze {
            period,
            width_bps,
            multiplier_bps,
        } => volatility::squeeze(period, width_bps, multiplier_bps),
        Strategy::Hull { period } => smoothing::hull(period),
        Strategy::Trix { period } => smoothing::trix(period),
        Strategy::ConnorsRsi {
            price_period,
            streak_period,
            rank_period,
            oversold,
            overbought,
        } => oscillators::connors_rsi(
            price_period,
            streak_period,
            rank_period,
            oversold,
            overbought,
        ),
        Strategy::ForceIndex { period } => volume::force_index(period),
        Strategy::EaseOfMovement { period } => volume::ease_of_movement(period),
        Strategy::PivotBreakout { level } => patterns::pivot_breakout(level),
        Strategy::Coppock {
            short,
            long,
            smoothing,
        } => smoothing::coppock(short, long, smoothing),
        Strategy::InsideBar { expiry } => patterns::inside_bar(expiry),
        Strategy::Engulfing => patterns::engulfing(),
        Strategy::GapReversal { gap_bps } => patterns::gap_reversal(gap_bps),
        Strategy::UlcerTrend {
            period,
            max_rms_bps,
        } => volatility::ulcer_trend(period, max_rms_bps),
        Strategy::Fisher {
            period,
            threshold_milli,
        } => oscillators::fisher(period, threshold_milli),
        Strategy::RelativeVigor { period } => patterns::relative_vigor(period),
        Strategy::BuyAndHold => {
            let mut first = Some(Side::Buy);
            Box::new(move |_| first.take())
        }
        Strategy::SmaCross { fast, slow } => {
            let mut short = Window::new(fast);
            let mut long = Window::new(slow);
            let mut previous = None;
            Box::new(move |bar| {
                let (a, b) = short.push(bar.close).zip(long.push(bar.close))?;
                // Each product is bounded by i64::MAX * MAX_PERIOD².
                crossover(&mut previous, (a * slow as i128).cmp(&(b * fast as i128)))
            })
        }
        Strategy::EmaCross { fast, slow } => {
            let mut pair = ema_pair(fast, slow);
            let mut previous = None;
            Box::new(move |bar| {
                let (a, b) = pair(bar.close)?;
                crossover(&mut previous, compare(a, b))
            })
        }
        Strategy::Donchian { entry, exit } => {
            let mut highs = Extreme::new(entry, true);
            let mut lows = Extreme::new(exit, false);
            let mut previous = None;
            Box::new(move |bar| {
                let channel = previous;
                previous = highs.push(bar.high).zip(lows.push(bar.low));
                let (upper, lower) = channel?;
                decide(bar.close > upper, bar.close < lower)
            })
        }
        Strategy::Rsi {
            period,
            oversold,
            overbought,
        } => {
            let mut prior = None;
            let mut level = oscillators::rsi(period);
            Box::new(move |bar| {
                let value = level(bar.close - prior.replace(bar.close)?)?;
                decide(
                    !compare(value, f64::from(oversold)).is_gt(),
                    !compare(value, f64::from(overbought)).is_lt(),
                )
            })
        }
        Strategy::Bollinger { period, width_bps } => {
            let mut window = Window::new(period);
            Box::new(move |bar| {
                let sum = window.push(bar.close)?;
                let distance = i128::from(bar.close) * period as i128 - sum;
                decide(
                    distance < 0 && below_band(&window, distance, width_bps),
                    distance >= 0,
                )
            })
        }
        Strategy::Macd { fast, slow, signal } => {
            let mut pair = ema_pair(fast, slow);
            let mut average = Smooth::new(signal, false);
            Box::new(move |bar| {
                let (a, b) = pair(bar.close)?;
                let line = a - b;
                let signal = average.push(line)?;
                let bias = compare(line, signal);
                decide(line > 0.0 && bias.is_gt(), line <= 0.0 || bias.is_lt())
            })
        }
        Strategy::Momentum {
            period,
            threshold_bps,
        } => {
            let mut history = VecDeque::new();
            Box::new(move |bar| {
                history.push_back(bar.close);
                if history.len() <= period {
                    return None;
                }
                let past = history.pop_front()?;
                let change = i128::from(bar.close - past) * 10_000;
                let threshold = i128::from(threshold_bps) * i128::from(past);
                decide(change > threshold, change < -threshold)
            })
        }
        Strategy::Supertrend {
            period,
            multiplier_bps,
        } => supertrend(period, multiplier_bps),
        Strategy::Stochastic {
            period,
            oversold,
            overbought,
        } => {
            let mut highs = Extreme::new(period, true);
            let mut lows = Extreme::new(period, false);
            Box::new(move |bar| {
                let (hi, lo) = highs.push(bar.high).zip(lows.push(bar.low))?;
                if hi == lo {
                    return None;
                }
                let level = i128::from(bar.close - lo) * 100;
                let range = i128::from(hi - lo);
                decide(
                    level <= range * i128::from(oversold),
                    level >= range * i128::from(overbought),
                )
            })
        }
        Strategy::VolumeBreakout { period, volume_bps } => {
            let mut highs = Extreme::new(period, true);
            let mut closes = Window::new(period);
            let mut volumes = VecDeque::new();
            let mut volume_sum = 0_u128;
            let mut previous = None;
            Box::new(move |bar| {
                let baseline = previous;
                previous = highs.push(bar.high).zip(closes.push(bar.close));
                let prior_volume = volume_sum;
                if volumes.len() == period
                    && let Some(old) = volumes.pop_front()
                {
                    volume_sum -= old;
                }
                volume_sum += u128::from(bar.volume);
                volumes.push_back(u128::from(bar.volume));
                let (high, sum) = baseline?;
                let confirmed = prior_volume > 0
                    && u128::from(bar.volume) * period as u128 * 10_000
                        >= prior_volume * u128::from(volume_bps);
                decide(
                    bar.close > high && confirmed,
                    i128::from(bar.close) * (period as i128) < sum,
                )
            })
        }
        Strategy::Keltner {
            period,
            multiplier_bps,
        } => {
            let mut range = atr(period);
            let mut center = Deviation::new(period);
            let mut prior = None;
            Box::new(move |bar| {
                let change = bar.close - prior.replace(bar.close).unwrap_or(bar.close);
                let (atr, deviation) = range(bar).zip(center.push(bar.close, change))?;
                let width = atr * f64::from(multiplier_bps) / 10_000.0;
                decide(compare(-deviation, width).is_gt(), deviation > 0.0)
            })
        }
    }
}
