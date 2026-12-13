//! Descriptive statistics on one uninterrupted replay account. No price
//! series, assumed calendar, annualization or changes to strategy selection.
use super::SimulationResult;
use crate::EquityPoint;
use serde::Serialize;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct ObservedRisk {
    /// Adjacent marked closes yielding a defined simple return.
    pub return_count: usize,
    /// Subset of valid returns strictly below zero.
    pub negative_returns: usize,
    /// Adjacent pairs without a usable base, never imputed or bridged.
    pub undefined_returns: usize,
    /// Sample SD of percent returns; absent for fewer than two returns.
    pub sample_volatility_pct: Option<f64>,
    /// RMS of negative parts over all valid returns; absent for no returns.
    pub downside_rms_pct: Option<f64>,
}

impl SimulationResult {
    /// Summarize this account's observed close-to-close equity returns,
    /// including warm-up and cash intervals. No assumed prehistory.
    pub fn observed_risk(&self) -> ObservedRisk {
        summarize(&self.equity)
    }
}

fn summarize(path: &[EquityPoint]) -> ObservedRisk {
    let mut risk = ObservedRisk::default();
    let (mut mean, mut m2, mut downside_squares) = (0.0, 0.0, 0.0);
    for pair in path.windows(2) {
        let (before, after) = (pair[0].equity_paise, pair[1].equity_paise);
        // A complete loss is a valid -100%. A later 0/0 is not a flat return.
        if before <= 0 || after < 0 {
            risk.undefined_returns += 1;
            continue;
        }
        // Subtract in integer paise first. Both marks are nonnegative, and
        // even the largest possible i64 return and its square fit in f64.
        let change = 100.0 * ((after - before) as f64 / before as f64);
        risk.return_count += 1;
        if change < 0.0 {
            risk.negative_returns += 1;
            downside_squares += change * change;
        }
        // Welford's recurrence avoids subtracting two large raw moments.
        let delta = change - mean;
        mean += delta / risk.return_count as f64;
        m2 += delta * (change - mean);
    }

    let n = risk.return_count;
    risk.sample_volatility_pct = (n >= 2).then(|| (m2 / (n - 1) as f64).sqrt());
    risk.downside_rms_pct = (n >= 1).then(|| (downside_squares / n as f64).sqrt());
    risk
}

#[cfg(test)]
mod tests {
    use super::*;

    fn risk(marks: &[i64]) -> ObservedRisk {
        let path: Vec<_> = marks
            .iter()
            .enumerate()
            .map(|(i, &equity_paise)| EquityPoint {
                date: format!("2025-01-{:02}", 1 + i * 3),
                cash_paise: equity_paise,
                shares: 0,
                equity_paise,
            })
            .collect();
        summarize(&path)
    }

    #[test]
    fn sample_spread_and_all_observation_downside_have_different_denominators() {
        // Three observations (+10%, -10%, 0%), not nine calendar days.
        let stats = risk(&[100, 110, 99, 99]);
        assert_eq!(stats.return_count, 3);
        assert_eq!(stats.negative_returns, 1);
        assert_eq!(stats.undefined_returns, 0);
        assert_eq!(stats.sample_volatility_pct, Some(10.0));
        assert!((stats.downside_rms_pct.unwrap() - 10.0 / 3.0_f64.sqrt()).abs() < 1e-12);
    }

    #[test]
    fn empty_short_flat_and_rising_accounts_are_distinct() {
        assert_eq!(risk(&[]), ObservedRisk::default());
        assert_eq!(risk(&[100]), ObservedRisk::default());
        let short = risk(&[100, 90]);
        assert_eq!(short.return_count, 1);
        assert_eq!(short.sample_volatility_pct, None);
        assert_eq!(short.downside_rms_pct, Some(10.0));
        let flat = risk(&[100, 100, 100]);
        assert_eq!(flat.sample_volatility_pct, Some(0.0));
        assert_eq!(flat.downside_rms_pct, Some(0.0));
        let rising = risk(&[100, 110, 132]);
        assert!(rising.sample_volatility_pct.unwrap() > 0.0);
        assert_eq!(rising.downside_rms_pct, Some(0.0));
    }

    #[test]
    fn zero_bases_are_not_flat_or_bridged_and_never_produce_nonfinite_values() {
        let stats = risk(&[100, 0, 0, 100]);
        assert_eq!(stats.return_count, 1);
        assert_eq!(stats.negative_returns, 1);
        assert_eq!(stats.undefined_returns, 2);
        assert_eq!(stats.downside_rms_pct, Some(100.0));
        assert_eq!(stats.sample_volatility_pct, None);
        let zeros = risk(&[0, 0, 0]);
        assert_eq!(zeros.undefined_returns, 2);
        assert_eq!(zeros.return_count, 0);
        assert_eq!(zeros.downside_rms_pct, None);
        assert_eq!(zeros.sample_volatility_pct, None);
        for marks in [[1, i64::MAX, 1], [i64::MAX, i64::MAX - 1, i64::MAX]] {
            let stats = risk(&marks);
            assert_eq!(stats.negative_returns, 1);
            for value in [stats.sample_volatility_pct, stats.downside_rms_pct] {
                assert!(value.is_some_and(|v| v.is_finite() && v > 0.0));
            }
        }
    }

    #[test]
    fn actual_fills_and_rounded_fees_can_leave_no_base_for_a_return() {
        use crate::strategies::{SimulationConfig, Strategy, simulate};
        use artha_domain::Bar;

        // One share at 2 paise plus a 1-paisa fee. Its later 1-paisa
        // sale incurs another 1-paisa fee, leaving the account at zero.
        let bars: Vec<_> = [(1, 1), (2, 2), (2, 1), (1, 1), (1, 1)]
            .into_iter()
            .enumerate()
            .map(|(i, (open, close))| Bar {
                instrument: "NSE:TEST".into(),
                date: format!("2025-01-{:02}", i + 1),
                open_paise: open,
                high_paise: open,
                low_paise: close,
                close_paise: close,
                volume: 1,
            })
            .collect();
        let config = SimulationConfig {
            initial_cash_paise: 3,
            fee_bps: 1,
            ..Default::default()
        };
        let rule = Strategy::Momentum {
            period: 1,
            threshold_bps: 0,
        };
        let account = simulate(&bars, rule, &config).unwrap().result;
        assert_eq!(
            account
                .equity
                .iter()
                .map(|p| p.equity_paise)
                .collect::<Vec<_>>(),
            [3, 3, 1, 0, 0]
        );
        let stats = account.observed_risk();
        assert_eq!(stats.return_count, 3);
        assert_eq!(stats.negative_returns, 2);
        assert_eq!(stats.undefined_returns, 1);
        let expected = ((100.0_f64.powi(2) + (200.0_f64 / 3.0).powi(2)) / 3.0).sqrt();
        assert!((stats.downside_rms_pct.unwrap() - expected).abs() < 1e-12);
    }
}
