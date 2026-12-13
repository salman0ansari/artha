//! Offline long/flat replay over completed, permissioned daily observations.
//!
//! Database callers must use `Database::simulation_history` before this layer:
//! a bare `Bar` cannot establish data rights. No order routing, network access,
//! implicit price adjustment, future bars or intraday path assumptions.
//! See `docs/strategies.md` for exact signal rules and limitations.

mod candle;
mod engine;
mod recipe;
mod risk;
mod signals;
pub mod walk_forward;

pub use candle::{PriceCandle, daily_signals};
pub use engine::{SimulationConfig, SimulationReport, SimulationResult, simulate};
pub use recipe::{Recipe, RecipeBundle};
pub use risk::ObservedRisk;

use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};

/// Bound all rolling state **before** any window arithmetic or allocation.
pub const MAX_PERIOD: usize = 4_096;

/// A declarative, closed set of algorithms. Not an executable plug-in format.
/// All lookbacks count observed sessions. 10,000 bps denotes a factor of 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Strategy {
    #[serde(deserialize_with = "empty_parameters")]
    BuyAndHold,
    Vortex {
        period: usize,
        min_spread_bps: u32,
    },
    Chandelier {
        period: usize,
        multiplier_bps: u32,
    },
    Squeeze {
        period: usize,
        width_bps: u32,
        multiplier_bps: u32,
    },
    Hull {
        period: usize,
    },
    Trix {
        period: usize,
    },
    ConnorsRsi {
        price_period: usize,
        streak_period: usize,
        rank_period: usize,
        oversold: u8,
        overbought: u8,
    },
    ForceIndex {
        period: usize,
    },
    EaseOfMovement {
        period: usize,
    },
    PivotBreakout {
        level: u8,
    },
    Coppock {
        short: usize,
        long: usize,
        smoothing: usize,
    },
    InsideBar {
        expiry: usize,
    },
    #[serde(deserialize_with = "empty_parameters")]
    Engulfing,
    GapReversal {
        gap_bps: u32,
    },
    UlcerTrend {
        period: usize,
        max_rms_bps: u32,
    },
    Fisher {
        period: usize,
        threshold_milli: u32,
    },
    RelativeVigor {
        period: usize,
    },
    Adx {
        period: usize,
        min_adx: u8,
    },
    Aroon {
        period: usize,
        threshold: u8,
    },
    Ichimoku {
        conversion: usize,
        base: usize,
        span: usize,
    },
    Cci {
        period: usize,
        threshold: u16,
    },
    Mfi {
        period: usize,
        oversold: u8,
        overbought: u8,
    },
    Obv {
        period: usize,
    },
    Vwma {
        period: usize,
    },
    Cmf {
        period: usize,
        threshold_bps: u32,
    },
    Kama {
        period: usize,
        fast: usize,
        slow: usize,
    },
    ParabolicSar {
        step_bps: u32,
        max_bps: u32,
    },
    Regression {
        period: usize,
        min_r2_bps: u32,
    },
    UltimateOscillator {
        short: usize,
        medium: usize,
        long: usize,
        oversold: u8,
        overbought: u8,
    },
    SmaCross {
        fast: usize,
        slow: usize,
    },
    EmaCross {
        fast: usize,
        slow: usize,
    },
    Donchian {
        entry: usize,
        exit: usize,
    },
    Rsi {
        period: usize,
        oversold: u8,
        overbought: u8,
    },
    Bollinger {
        period: usize,
        width_bps: u32,
    },
    Macd {
        fast: usize,
        slow: usize,
        signal: usize,
    },
    Momentum {
        period: usize,
        threshold_bps: u32,
    },
    Supertrend {
        period: usize,
        multiplier_bps: u32,
    },
    Stochastic {
        period: usize,
        oversold: u8,
        overbought: u8,
    },
    VolumeBreakout {
        period: usize,
        volume_bps: u32,
    },
    Keltner {
        period: usize,
        multiplier_bps: u32,
    },
}

// Internally tagged unit variants otherwise swallow extra manifest keys.
fn empty_parameters<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Empty {}
    Empty::deserialize(d).map(|_| ())
}

fn window(n: usize) -> Result<()> {
    ensure!(
        (1..=MAX_PERIOD).contains(&n),
        "expected a period in 1..={MAX_PERIOD}"
    );
    Ok(())
}

fn pair(fast: usize, slow: usize) -> Result<()> {
    window(fast)?;
    window(slow)?;
    ensure!(fast < slow, "expected fast < slow");
    Ok(())
}

fn factor(bps: u32) -> Result<()> {
    ensure!(
        (1..=100_000).contains(&bps),
        "expected a multiplier in 1..=100000 bps"
    );
    Ok(())
}

fn thresholds(oversold: u8, overbought: u8) -> Result<()> {
    ensure!(
        oversold < overbought && overbought <= 100,
        "expected 0 <= oversold < overbought <= 100"
    );
    Ok(())
}

// Round the square root to the nearest integer without float arithmetic.
fn hull_smoothing(n: usize) -> usize {
    let floor = n.isqrt();
    floor + usize::from(n - floor * floor > floor)
}

impl Strategy {
    /// Stable identifier, identical to the serialized `type` value.
    pub const fn name(self) -> &'static str {
        match self {
            Self::BuyAndHold => "buy_and_hold",
            Self::Vortex { .. } => "vortex",
            Self::Chandelier { .. } => "chandelier",
            Self::Squeeze { .. } => "squeeze",
            Self::Hull { .. } => "hull",
            Self::Trix { .. } => "trix",
            Self::ConnorsRsi { .. } => "connors_rsi",
            Self::ForceIndex { .. } => "force_index",
            Self::EaseOfMovement { .. } => "ease_of_movement",
            Self::PivotBreakout { .. } => "pivot_breakout",
            Self::Coppock { .. } => "coppock",
            Self::InsideBar { .. } => "inside_bar",
            Self::Engulfing => "engulfing",
            Self::GapReversal { .. } => "gap_reversal",
            Self::UlcerTrend { .. } => "ulcer_trend",
            Self::Fisher { .. } => "fisher",
            Self::RelativeVigor { .. } => "relative_vigor",
            Self::Adx { .. } => "adx",
            Self::Aroon { .. } => "aroon",
            Self::Ichimoku { .. } => "ichimoku",
            Self::Cci { .. } => "cci",
            Self::Mfi { .. } => "mfi",
            Self::Obv { .. } => "obv",
            Self::Vwma { .. } => "vwma",
            Self::Cmf { .. } => "cmf",
            Self::Kama { .. } => "kama",
            Self::ParabolicSar { .. } => "parabolic_sar",
            Self::Regression { .. } => "regression",
            Self::UltimateOscillator { .. } => "ultimate_oscillator",
            Self::SmaCross { .. } => "sma_cross",
            Self::EmaCross { .. } => "ema_cross",
            Self::Donchian { .. } => "donchian",
            Self::Rsi { .. } => "rsi",
            Self::Bollinger { .. } => "bollinger",
            Self::Macd { .. } => "macd",
            Self::Momentum { .. } => "momentum",
            Self::Supertrend { .. } => "supertrend",
            Self::Stochastic { .. } => "stochastic",
            Self::VolumeBreakout { .. } => "volume_breakout",
            Self::Keltner { .. } => "keltner",
        }
    }

    pub const fn requires_volume(self) -> bool {
        matches!(
            self,
            Self::VolumeBreakout { .. }
                | Self::Obv { .. }
                | Self::Mfi { .. }
                | Self::Vwma { .. }
                | Self::Cmf { .. }
                | Self::ForceIndex { .. }
                | Self::EaseOfMovement { .. }
        )
    }

    /// Validate all parameters, including those that affect warm-up. Require
    /// enough history for a first decision and the following observed open.
    /// Flat prices or an absent crossover can still yield no fills.
    pub fn minimum_bars(self) -> Result<usize> {
        let observations = match self {
            Self::BuyAndHold => 1,
            Self::Vortex {
                period,
                min_spread_bps,
            } => {
                window(period)?;
                ensure!(
                    min_spread_bps < 10_000,
                    "expected Vortex spread below 10000 bps"
                );
                period + 1
            }
            Self::Chandelier {
                period,
                multiplier_bps,
            } => {
                window(period)?;
                factor(multiplier_bps)?;
                period + 1
            }
            Self::Squeeze {
                period,
                width_bps,
                multiplier_bps,
            } => {
                window(period)?;
                factor(width_bps)?;
                factor(multiplier_bps)?;
                ensure!(period >= 3, "expected squeeze period >= 3");
                period + 1
            }
            Self::Hull { period } => {
                window(period)?;
                ensure!(period >= 4, "expected Hull period >= 4");
                period + hull_smoothing(period)
            }
            Self::Trix { period } => {
                window(period)?;
                ensure!(period >= 2, "expected TRIX period >= 2");
                3 * period - 1
            }
            Self::ConnorsRsi {
                price_period,
                streak_period,
                rank_period,
                oversold,
                overbought,
            } => {
                window(price_period)?;
                window(streak_period)?;
                window(rank_period)?;
                thresholds(oversold, overbought)?;
                1 + price_period.max(streak_period).max(rank_period + 1)
            }
            Self::ForceIndex { period } | Self::EaseOfMovement { period } => {
                window(period)?;
                period + 1
            }
            Self::PivotBreakout { level } => {
                ensure!((1..=3).contains(&level), "expected pivot level in 1..=3");
                2
            }
            Self::Coppock {
                short,
                long,
                smoothing,
            } => {
                pair(short, long)?;
                window(smoothing)?;
                long + smoothing
            }
            Self::InsideBar { expiry } => {
                window(expiry)?;
                3
            }
            Self::Engulfing => 2,
            Self::GapReversal { gap_bps } => {
                ensure!(
                    (1..10_000).contains(&gap_bps),
                    "expected gap in 1..=9999 bps"
                );
                2
            }
            Self::UlcerTrend {
                period,
                max_rms_bps,
            } => {
                window(period)?;
                ensure!(
                    period >= 2 && max_rms_bps < 10_000,
                    "expected ulcer period >= 2 and max_rms_bps < 10000"
                );
                2 * period - 1
            }
            Self::Fisher {
                period,
                threshold_milli,
            } => {
                window(period)?;
                ensure!(
                    period >= 2 && (1..=7500).contains(&threshold_milli),
                    "expected Fisher period >= 2 and threshold in 1..=7500 thousandths"
                );
                period + 1
            }
            Self::RelativeVigor { period } => {
                window(period)?;
                period + 7
            }
            Self::Adx { period, min_adx } => {
                window(period)?;
                ensure!(
                    period >= 2 && (1..=100).contains(&min_adx),
                    "expected ADX period >= 2 and min_adx in 1..=100"
                );
                period * 2
            }
            Self::Aroon { period, threshold } => {
                window(period)?;
                ensure!(
                    period >= 2 && (1..=100).contains(&threshold),
                    "expected Aroon period >= 2 and threshold in 1..=100"
                );
                period + 1
            }
            Self::Ichimoku {
                conversion,
                base,
                span,
            } => {
                pair(conversion, base)?;
                pair(base, span)?;
                span + base
            }
            Self::Cci { period, threshold } => {
                window(period)?;
                ensure!(
                    period >= 2 && threshold > 0 && usize::from(threshold) * 3 <= period * 100,
                    "CCI needs at least two bars and a reachable positive threshold"
                );
                period
            }
            Self::Obv { period } | Self::Vwma { period } => {
                window(period)?;
                ensure!(period >= 2, "expected volume trend period >= 2");
                period + 1
            }
            Self::Cmf {
                period,
                threshold_bps,
            } => {
                window(period)?;
                ensure!(
                    threshold_bps < 10_000,
                    "expected CMF threshold below 10000 bps"
                );
                period
            }
            Self::Kama { period, fast, slow } => {
                window(period)?;
                pair(fast, slow)?;
                ensure!(period >= 2, "expected KAMA period >= 2");
                period + 1
            }
            Self::ParabolicSar { step_bps, max_bps } => {
                ensure!(
                    step_bps > 0 && step_bps <= max_bps && max_bps <= 10_000,
                    "expected 0 < step_bps <= max_bps <= 10000"
                );
                3
            }
            Self::Regression { period, min_r2_bps } => {
                window(period)?;
                ensure!(
                    period >= 3 && min_r2_bps <= 10_000,
                    "expected regression period >= 3 and min_r2_bps <= 10000"
                );
                period
            }
            Self::UltimateOscillator {
                short,
                medium,
                long,
                oversold,
                overbought,
            } => {
                pair(short, medium)?;
                pair(medium, long)?;
                thresholds(oversold, overbought)?;
                long + 1
            }
            Self::SmaCross { fast, slow } | Self::EmaCross { fast, slow } => {
                pair(fast, slow)?;
                slow + 1
            }
            Self::Donchian { entry, exit } => {
                window(entry)?;
                window(exit)?;
                ensure!(exit <= entry, "expected exit <= entry");
                entry + 1
            }
            Self::Mfi {
                period,
                oversold,
                overbought,
            }
            | Self::Rsi {
                period,
                oversold,
                overbought,
            }
            | Self::Stochastic {
                period,
                oversold,
                overbought,
            } => {
                window(period)?;
                thresholds(oversold, overbought)?;
                period + usize::from(!matches!(self, Self::Stochastic { .. }))
            }
            Self::Bollinger { period, width_bps } => {
                window(period)?;
                factor(width_bps)?;
                // For population standard deviation, no observation can be
                // strictly more than sqrt(n-1) standard deviations from mean.
                ensure!(
                    u64::from(width_bps).pow(2) < (period - 1) as u64 * 100_000_000,
                    "Bollinger width cannot trigger at this period"
                );
                period
            }
            Self::Macd { fast, slow, signal } => {
                pair(fast, slow)?;
                window(signal)?;
                ensure!(signal > 1, "expected MACD signal > 1");
                slow + signal - 1
            }
            Self::Momentum {
                period,
                threshold_bps,
            } => {
                window(period)?;
                ensure!(
                    threshold_bps < 10_000,
                    "expected momentum threshold below 10000 bps"
                );
                period + 1
            }
            Self::Supertrend {
                period,
                multiplier_bps,
            }
            | Self::Keltner {
                period,
                multiplier_bps,
            } => {
                window(period)?;
                factor(multiplier_bps)?;
                if matches!(self, Self::Keltner { .. }) {
                    ensure!(period > 1, "expected Keltner period > 1");
                    period
                } else {
                    // Initialize bearish at the ATR seed, then allow a flip.
                    period + 1
                }
            }
            Self::VolumeBreakout { period, volume_bps } => {
                window(period)?;
                factor(volume_bps)?;
                period + 1
            }
        };
        Ok(observations + 1)
    }

    /// Illustrative parameters, not an optimization, ranking or recommendation.
    pub fn presets() -> Vec<Self> {
        vec![
            Self::BuyAndHold,
            Self::SmaCross { fast: 5, slow: 20 },
            Self::EmaCross { fast: 5, slow: 20 },
            Self::Donchian {
                entry: 20,
                exit: 10,
            },
            Self::Rsi {
                period: 14,
                oversold: 30,
                overbought: 70,
            },
            Self::Bollinger {
                period: 20,
                width_bps: 20_000,
            },
            Self::Macd {
                fast: 12,
                slow: 26,
                signal: 9,
            },
            Self::Momentum {
                period: 20,
                threshold_bps: 0,
            },
            Self::Supertrend {
                period: 10,
                multiplier_bps: 30_000,
            },
            Self::Stochastic {
                period: 14,
                oversold: 20,
                overbought: 80,
            },
            Self::VolumeBreakout {
                period: 20,
                volume_bps: 15_000,
            },
            Self::Keltner {
                period: 20,
                multiplier_bps: 20_000,
            },
            Self::Adx {
                period: 14,
                min_adx: 25,
            },
            Self::Aroon {
                period: 25,
                threshold: 50,
            },
            Self::Ichimoku {
                conversion: 9,
                base: 26,
                span: 52,
            },
            Self::Cci {
                period: 20,
                threshold: 100,
            },
            Self::Mfi {
                period: 14,
                oversold: 20,
                overbought: 80,
            },
            Self::Obv { period: 20 },
            Self::Vwma { period: 20 },
            Self::Cmf {
                period: 20,
                threshold_bps: 500,
            },
            Self::Kama {
                period: 10,
                fast: 2,
                slow: 30,
            },
            Self::ParabolicSar {
                step_bps: 200,
                max_bps: 2000,
            },
            Self::Regression {
                period: 20,
                min_r2_bps: 5000,
            },
            Self::UltimateOscillator {
                short: 7,
                medium: 14,
                long: 28,
                oversold: 30,
                overbought: 70,
            },
            Self::Vortex {
                period: 14,
                min_spread_bps: 500,
            },
            Self::Chandelier {
                period: 22,
                multiplier_bps: 30000,
            },
            Self::Squeeze {
                period: 20,
                width_bps: 20000,
                multiplier_bps: 15000,
            },
            Self::Hull { period: 16 },
            Self::Trix { period: 15 },
            Self::ConnorsRsi {
                price_period: 3,
                streak_period: 2,
                rank_period: 50,
                oversold: 10,
                overbought: 90,
            },
            Self::ForceIndex { period: 13 },
            Self::EaseOfMovement { period: 14 },
            Self::PivotBreakout { level: 1 },
            Self::Coppock {
                short: 11,
                long: 14,
                smoothing: 10,
            },
            Self::InsideBar { expiry: 3 },
            Self::Engulfing,
            Self::GapReversal { gap_bps: 100 },
            Self::UlcerTrend {
                period: 14,
                max_rms_bps: 500,
            },
            Self::Fisher {
                period: 10,
                threshold_milli: 1000,
            },
            Self::RelativeVigor { period: 10 },
        ]
    }
}
