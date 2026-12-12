//! The selected in-memory market is immutable, including its venue, quote,
//! source and UTC window. Only the dedicated fractional simulator receives it.
use super::{
    Desk, Form, Lab, Outcome, Pane,
    model::{self, Input},
    report::Report,
};
use anyhow::{Context as _, Result, ensure};
use artha_analytics::strategies::Strategy;
use artha_crypto::{
    Series,
    backtest::{self, SimulationConfig},
};
use gpui::Context;
use std::sync::Arc;

pub const LOT: usize = model::SETTINGS;
pub const PRECISION: usize = LOT + 1;
pub const SETTINGS: usize = PRECISION + 1;

pub struct Request {
    series: Arc<Series>,
    from: Option<String>,
    through: Option<String>,
    strategy: Strategy,
    config: SimulationConfig,
}

impl Request {
    pub fn from_form(form: &Form) -> Result<Self> {
        let series = form.spot.as_ref().context("No selected spot series.")?;
        ensure!(
            series.interval == "1d",
            "Only completed 1d UTC candles can be replayed."
        );
        ensure!(
            form.fields[model::SYMBOL].value == series.key(),
            "Selected market changed."
        );
        let (from, through) = form.bounds()?;
        let config = SimulationConfig {
            initial_cash: form.fields[3]
                .value
                .parse()
                .with_context(|| format!("Enter initial cash in {}.", series.quote))?,
            quote_asset: series.quote.clone(),
            quote_decimals: form.fields[PRECISION]
                .value
                .parse()
                .context("Enter quote settlement precision, 0–8.")?,
            lot_size: form.fields[LOT]
                .value
                .parse()
                .with_context(|| format!("Enter a positive lot size in {}.", series.base))?,
            allocation_bps: form.bps(4)?,
            fee_bps: form.bps(5)?,
            slippage_bps: form.bps(6)?,
        };
        Ok(Self {
            series: series.clone(),
            from,
            through,
            strategy: form.strategy()?,
            config,
        })
    }

    pub fn evaluate(&self) -> Result<Outcome> {
        let series = self
            .series
            .window(self.from.as_deref(), self.through.as_deref())?;
        let report = backtest::simulate(&series, self.strategy, &self.config)?;
        let mut out = Outcome::new(Report::spot(report)?, 0)?;
        out.gaps = series
            .bars
            .iter()
            .enumerate()
            .filter_map(|(at, bar)| (bar.missing_before > 0).then_some(at))
            .collect();
        Ok(out)
    }
}

impl Lab {
    pub fn for_spot(series: Arc<Series>, demo: bool) -> Result<Self> {
        ensure!(
            series.interval == "1d",
            "Only completed 1d UTC candles can be replayed."
        );
        ensure!(!series.bars.is_empty(), "No spot observations.");
        let mut lab = Self::new(&series.key());
        let index = lab
            .models
            .iter()
            .position(|s| s.name() == "sma_cross")
            .unwrap_or(0);
        lab.choose(index);
        let form = &mut lab.form;
        form.fields.truncate(model::SETTINGS);
        form.fields[model::SYMBOL].label = "Market · locked".into();
        form.fields[model::FROM].label = "From · UTC".into();
        form.fields[model::THROUGH].label = "Through · UTC".into();
        form.fields[3] = Input::new(&format!("Cash · {}", series.quote), String::new());
        // Only synthetic data carries example lot/cost assumptions. INR
        // settlement is fixed in paise by the engine; no other local quote
        // receives an inferred precision or implicit conversion.
        form.fields
            .push(Input::new(&format!("Lot · {}", series.base), String::new()));
        form.fields.push(Input::new(
            &format!("{} decimals", series.quote),
            if series.quote == "INR" {
                "2".into()
            } else {
                String::new()
            },
        ));
        if demo {
            form.fields[3].value = "10000".into();
            form.fields[5].value = "10".into();
            form.fields[6].value = "15".into();
            form.fields[LOT].value = "0.00000001".into();
            if series.quote != "INR" {
                form.fields[PRECISION].value = "6".into();
            }
        }
        form.spot = Some(series);
        form.change_strategy(lab.models[lab.selected]);
        Ok(lab)
    }
}

impl Desk {
    pub fn open_spot_lab(&mut self, cx: &mut Context<Self>) {
        if self.pane.is_some() || self.loading || self.picking {
            return;
        }
        let Some(series) = self.explorer.series_arc() else {
            return;
        };
        match Lab::for_spot(series.clone(), self.view.demo) {
            Ok(lab) => {
                self.explorer.field = None;
                self.explorer.crypto.query = None;
                self.explorer.crypto.hover = None;
                self.error = None;
                self.pane = Some(Pane::Lab(Box::new(lab)));
                if self.view.demo {
                    self.run_lab(cx);
                }
            }
            Err(error) => self.error = Some(error.to_string()),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab::Unit;
    use artha_crypto::{DEMO_CSV, Decimal, read_csv};
    use std::sync::Arc;

    fn market(key: &str) -> Result<Arc<Series>> {
        read_csv(DEMO_CSV.as_bytes())?
            .into_iter()
            .find(|s| s.key() == key)
            .map(Arc::new)
            .context("missing demo series")
    }

    #[test]
    fn fractional_projection_preserves_every_trade_mark_and_benchmark_atom() -> Result<()> {
        for key in ["DEMO:BTC/INR@1d", "DEMO:BTC/USDT@1d"] {
            let selected = market(key)?;
            let lab = Lab::for_spot(selected.clone(), true)?;
            let request = Request::from_form(&lab.form)?;
            assert!(Arc::ptr_eq(&selected, &request.series));
            assert!(lab.form.experiment().is_err(), "spot is not a stock key");
            let expected = backtest::simulate(&selected, request.strategy, &request.config)?;
            let out = request.evaluate()?;
            let report = &out.report;
            assert_eq!(report.instrument, key);
            assert_eq!(report.unit.base(), "BTC");
            assert_eq!(report.unit.quote(), selected.quote);
            assert_eq!(
                report.result.ending_equity,
                expected.result.ending_equity.atoms()
            );
            assert_eq!(report.result.fees, expected.result.fees.atoms());
            assert_eq!(report.result.slippage, expected.result.slippage.atoms());
            assert_eq!(
                report.buy_and_hold.ending_equity,
                expected.buy_and_hold.ending_equity.atoms()
            );
            assert_eq!(report.result.equity.len(), expected.result.equity.len());
            for (mark, actual) in report.result.equity.iter().zip(&expected.result.equity) {
                assert_eq!(mark.cash, actual.cash.atoms());
                assert_eq!(mark.equity, actual.equity.atoms());
                assert_eq!(mark.quantity, actual.quantity.atoms());
                assert_eq!(
                    report.unit.cash(mark.equity).parse::<Decimal>()?,
                    actual.equity
                );
            }
            assert!(!report.result.trades.is_empty());
            for (fill, actual) in report.result.trades.iter().zip(&expected.result.trades) {
                assert_eq!(fill.quantity, actual.quantity.atoms());
                assert_eq!(fill.open, actual.open.atoms());
                assert_eq!(fill.fill, actual.fill.atoms());
                assert_eq!(fill.fee, actual.fee.atoms());
                assert!(fill.quantity > 0 && fill.quantity < Decimal::SCALE);
                assert_eq!(report.unit.price(fill.fill), actual.fill.to_string());
                assert_eq!(
                    report.unit.quantity(fill.quantity),
                    actual.quantity.to_string()
                );
                assert!(fill.signal_date < fill.date);
            }
            let worst = out.drawdown.iter().copied().fold(0.0, f64::max);
            assert!((worst - expected.result.max_drawdown_pct).abs() < 1e-8);
        }
        Ok(())
    }

    #[test]
    fn local_market_has_no_implicit_capital_lot_or_non_inr_precision() -> Result<()> {
        let series = market("DEMO:BTC/USDT@1d")?;
        let mut lab = Lab::for_spot(series, false)?;
        assert!(lab.form.fields[3].value.is_empty());
        assert!(lab.form.fields[LOT].value.is_empty());
        assert!(lab.form.fields[PRECISION].value.is_empty());
        assert!(Request::from_form(&lab.form).is_err());
        assert!(
            lab.form
                .edit(model::SYMBOL, true, Some("NSE:TEST"))
                .is_err()
        );
        for (i, text) in [
            (model::FROM, "2025-02-10"),
            (model::THROUGH, "2025-04-28"),
            (3, "25000.000001"),
            (4, "7500"),
            (5, "10"),
            (6, "5"),
            (LOT, "0.000123"),
            (PRECISION, "6"),
        ] {
            lab.form.edit(i, true, Some(text))?;
        }
        let request = Request::from_form(&lab.form)?;
        let out = request.evaluate()?;
        assert_eq!(out.report.first_date, "2025-02-10");
        assert_eq!(out.report.last_date, "2025-04-28");
        assert_eq!(out.report.unit.cash(out.report.initial), "25000.000001");
        assert!(!out.report.result.trades.is_empty());
        assert!(
            out.report
                .result
                .trades
                .iter()
                .all(|t| t.quantity.is_multiple_of(request.config.lot_size.atoms()))
        );
        lab.form.edit(PRECISION, true, Some("5"))?;
        assert!(
            Request::from_form(&lab.form)?.evaluate().is_err(),
            "reject unrepresentable cash"
        );
        lab.form.edit(PRECISION, true, Some("9"))?;
        assert!(Request::from_form(&lab.form)?.evaluate().is_err());
        Ok(())
    }

    #[test]
    fn hourly_candles_bad_quote_and_invalid_inr_precision_are_rejected() -> Result<()> {
        assert!(Lab::for_spot(market("DEMO:ETH/BTC@1h")?, true).is_err());
        let mut lab = Lab::for_spot(market("DEMO:BTC/INR@1d")?, true)?;
        let mut wrong = Request::from_form(&lab.form)?;
        wrong.config.quote_asset = "USDT".into();
        assert!(wrong.evaluate().is_err());
        lab.form.edit(PRECISION, true, Some("3"))?;
        assert!(Request::from_form(&lab.form)?.evaluate().is_err());
        lab.form.edit(PRECISION, true, Some("2"))?;
        lab.form.edit(LOT, true, Some("0"))?;
        assert!(Request::from_form(&lab.form)?.evaluate().is_err());
        lab.form.fields[model::SYMBOL].value = "DEMO:BTC/USDT@1d".into();
        assert!(Request::from_form(&lab.form).is_err());
        Ok(())
    }

    #[test]
    fn missing_utc_days_split_chart_and_are_not_fabricated_as_marks() -> Result<()> {
        let reduced = DEMO_CSV
            .lines()
            .filter(|line| !line.contains("2025-03-01T") && !line.contains("2025-03-02T"))
            .collect::<Vec<_>>()
            .join("\n");
        let series = read_csv(reduced.as_bytes())?
            .into_iter()
            .find(|s| s.key() == "DEMO:BTC/INR@1d")
            .unwrap();
        let mut lab = Lab::for_spot(Arc::new(series), true)?;
        let out = Request::from_form(&lab.form)?.evaluate()?;
        assert_eq!(out.gaps, vec![28]);
        assert_eq!(out.report.bars, 88);
        assert!(matches!(out.report.unit, Unit::Spot { missing: 2, .. }));
        assert_eq!(out.report.result.equity[27].date, "2025-02-28");
        assert_eq!(out.report.result.equity[28].date, "2025-03-03");
        lab.form.edit(model::FROM, true, Some("2025-03-03"))?;
        let after = Request::from_form(&lab.form)?.evaluate()?;
        assert!(after.gaps.is_empty());
        Ok(())
    }

    #[test]
    fn every_typed_strategy_retains_its_own_settings_and_explicit_spot_contract() -> Result<()> {
        let series = market("DEMO:BTC/USDT@1d")?;
        let mut lab = Lab::for_spot(series.clone(), true)?;
        for (i, preset) in Strategy::presets().into_iter().enumerate() {
            lab.choose(i);
            let request = Request::from_form(&lab.form)?;
            assert_eq!(request.strategy, preset);
            assert_eq!(request.config.quote_asset, "USDT");
            assert_eq!(request.config.lot_size.atoms(), 1);
            if preset.minimum_bars()? <= series.bars.len() {
                let out = request.evaluate()?;
                assert_eq!(out.report.bars, series.bars.len());
            } else {
                assert!(request.evaluate().is_err());
            }
        }
        Ok(())
    }

    #[test]
    fn settlement_ticks_do_not_duplicate_or_round_through_f64() {
        let unit = Unit::Spot {
            base: "BTC".into(),
            quote: "USDT".into(),
            decimals: 6,
            missing: 0,
        };
        let low = 9_007_199_254_740_993_u128 * 100;
        assert_eq!(unit.tick(low, low + 100, 0), "9007199254.740994");
        assert_eq!(unit.tick(low, low + 100, 2), "");
        assert_eq!(unit.tick(low, low + 100, 4), "9007199254.740993");
        assert_eq!(Unit::Equity.tick(100, 100, 2), "1.00");
    }
}
