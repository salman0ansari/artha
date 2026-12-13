//! Worker-side operations and exact form values. A chart snapshot is NOT an
//! input to a simulation: the database permission gate applies to all history.
use super::{report::Report, spot};
use anyhow::{Context, Result, ensure};
use artha_analytics::strategies::{SimulationConfig, Strategy, simulate};
use artha_data::Database;
use artha_domain::{format_inr, normalize_instrument, parse_inr, validate_date};
use serde_json::Value;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

pub const SETTINGS: usize = 7;
pub const SYMBOL: usize = 0;
pub const FROM: usize = 1;
pub const THROUGH: usize = 2;

pub struct Input {
    pub label: String,
    pub value: String,
    pub key: Option<String>,
}

impl Input {
    pub(super) fn new(label: &str, value: String) -> Self {
        Self {
            label: label.into(),
            value,
            key: None,
        }
    }
}

pub fn title(strategy: Strategy) -> String {
    strategy
        .name()
        .split('_')
        .map(|part| match part {
            "rsi" | "ema" | "sma" | "macd" | "atr" | "vwap" | "roc" | "adx" | "cci" | "mfi"
            | "wma" | "obv" | "trix" | "dema" | "vwma" | "cmf" | "kama" | "sar" | "tema"
            | "dmi" | "cmo" | "tsi" | "hma" | "ppo" | "dpo" | "tma" | "pvo" => {
                part.to_ascii_uppercase()
            }
            "and" => "&".into(),
            other => {
                let mut text = other.to_owned();
                if let Some(first) = text.get_mut(..1) {
                    first.make_ascii_uppercase()
                }
                text
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub struct Form {
    pub spot: Option<Arc<artha_crypto::Series>>,
    pub fields: Vec<Input>,
    pub strategy: Strategy,
}

impl Form {
    pub fn new(symbol: &str, strategy: Strategy) -> Self {
        let defaults = SimulationConfig::default();
        let fields = vec![
            Input::new("Instrument", symbol.into()),
            Input::new("From · IST", String::new()),
            Input::new("Through · IST", String::new()),
            Input::new(
                "Initial cash · INR",
                format_inr(defaults.initial_cash_paise),
            ),
            Input::new("Allocation · bp", defaults.allocation_bps.to_string()),
            Input::new("Fee · bp", defaults.fee_bps.to_string()),
            Input::new("Slippage · bp", defaults.slippage_bps.to_string()),
        ];
        let mut form = Self {
            fields,
            strategy,
            spot: None,
        };
        form.change_strategy(strategy);
        form
    }

    pub fn for_recipe(&self, recipe: &artha_analytics::strategies::Recipe) -> Self {
        let mut form = Self::new(&self.fields[SYMBOL].value, recipe.strategy);
        for i in [FROM, THROUGH] {
            form.fields[i].value.clone_from(&self.fields[i].value);
        }
        let config = recipe.config;
        form.fields[3].value = format_inr(config.initial_cash_paise);
        form.fields[4].value = config.allocation_bps.to_string();
        form.fields[5].value = config.fee_bps.to_string();
        form.fields[6].value = config.slippage_bps.to_string();
        form
    }

    pub fn settings(&self) -> usize {
        if self.spot.is_some() {
            spot::SETTINGS
        } else {
            SETTINGS
        }
    }

    pub fn change_strategy(&mut self, strategy: Strategy) {
        self.strategy = strategy;
        self.fields.truncate(self.settings());
        // Ask the typed preset for its parameter names rather than duplicating
        // the strategy library and its defaults inside the desktop.
        let Value::Object(values) = serde_json::to_value(strategy).expect("preset serializes")
        else {
            return;
        };
        let mut params: Vec<_> = values
            .into_iter()
            .filter(|(name, _)| name != "type")
            .collect();
        params.sort_by_key(|(name, _)| match name.as_str() {
            "fast" | "period" | "entry" => 0,
            "slow" | "oversold" | "exit" => 1,
            "signal" | "overbought" => 2,
            _ => 3,
        });
        for (key, value) in params {
            let mut label = key.replace("_bps", " · bp").replace('_', " ");
            if let Some(first) = label.get_mut(..1) {
                first.make_ascii_uppercase();
            }
            self.fields.push(Input {
                label,
                value: value.to_string(),
                key: Some(key),
            });
        }
    }

    pub fn strategy(&self) -> Result<Strategy> {
        let mut values = serde_json::to_value(self.strategy)?;
        for input in &self.fields[self.settings()..] {
            let name = input.key.as_deref().context("missing strategy parameter")?;
            let value = input
                .value
                .parse::<u64>()
                .with_context(|| format!("{} needs a whole number.", input.label))?;
            values[name] = Value::from(value);
        }
        let strategy: Strategy =
            serde_json::from_value(values).context("Check the strategy parameters.")?;
        strategy.minimum_bars()?;
        Ok(strategy)
    }

    /// Tab follows the visible order. The typed model lives at the end of
    /// the vector so changing it never rewrites the dates or cash budget.
    pub fn next_input(&self, current: Option<usize>, back: bool) -> usize {
        let first = if self.spot.is_some() { FROM } else { SYMBOL };
        let order = (first..=THROUGH)
            .chain(self.settings()..self.fields.len())
            .chain(THROUGH + 1..self.settings())
            .collect::<Vec<_>>();
        let n = order.len();
        let Some(i) = order.iter().position(|&ix| current == Some(ix)) else {
            return order[if back { n - 1 } else { 0 }];
        };
        order[(i + if back { n - 1 } else { 1 }) % n]
    }

    pub fn edit(&mut self, index: usize, replace: bool, content: Option<&str>) -> Result<()> {
        let spot = self.spot.is_some();
        ensure!(!spot || index != SYMBOL, "The selected market is locked.");
        let field = self.fields.get_mut(index).context("unknown field")?;
        let mut text = if replace {
            String::new()
        } else {
            field.value.clone()
        };
        if let Some(content) = content {
            let (limit, extra) = match index {
                SYMBOL => (28, ":&_.-"),
                FROM | THROUGH => (10, "-"),
                3 | spot::LOT if spot => (40, "."),
                3 => (22, "."),
                _ => (10, ""),
            };
            if text.len() + content.len() > limit
                || !content.bytes().all(|b| {
                    b.is_ascii_digit()
                        || extra.as_bytes().contains(&b)
                        || (index == SYMBOL && b.is_ascii_alphabetic())
                })
            {
                anyhow::bail!("Invalid {}. The previous value was kept.", field.label);
            }
            text.push_str(&content.to_ascii_uppercase());
        } else {
            text.pop();
        }
        field.value = text;
        Ok(())
    }

    pub(super) fn bounds(&self) -> Result<(Option<String>, Option<String>)> {
        let date = |index: usize| -> Result<Option<String>> {
            let field = &self.fields[index];
            if field.value.is_empty() {
                return Ok(None);
            }
            validate_date(&field.value).with_context(|| field.label.clone())?;
            Ok(Some(field.value.clone()))
        };
        let (from, through) = (date(FROM)?, date(THROUGH)?);
        if let (Some(a), Some(b)) = (&from, &through) {
            ensure!(a < b, "From must precede Through.")
        }
        Ok((from, through))
    }

    pub(super) fn bps(&self, index: usize) -> Result<u32> {
        self.fields[index]
            .value
            .parse::<u32>()
            .with_context(|| format!("{} must be a whole number.", self.fields[index].label))
    }

    pub(super) fn execution(&self) -> Result<SimulationConfig> {
        let config = SimulationConfig {
            initial_cash_paise: parse_inr(&self.fields[3].value).context("Initial cash")?,
            allocation_bps: self.bps(4)?,
            fee_bps: self.bps(5)?,
            slippage_bps: self.bps(6)?,
        };
        config.validate()?;
        Ok(config)
    }

    pub fn experiment(&self) -> Result<Experiment> {
        ensure!(self.spot.is_none(), "Spot history is not stock history.");
        let symbol = normalize_instrument(&self.fields[SYMBOL].value)?;
        let (from, through) = self.bounds()?;
        let config = self.execution()?;
        Ok(Experiment {
            symbol,
            from,
            through,
            config,
            strategy: self.strategy()?,
        })
    }
}

#[derive(PartialEq)]
pub struct Experiment {
    pub symbol: String,
    pub from: Option<String>,
    pub through: Option<String>,
    pub config: SimulationConfig,
    pub strategy: Strategy,
}

impl Experiment {
    pub fn evaluate(&self, db: &Database) -> Result<Outcome> {
        // Always gate the complete instrument first, even when an excluded
        // observation would fall outside the requested date range.
        let history = db.simulation_history(&self.symbol)?;
        ensure!(
            !history.is_empty(),
            "No local history for {}. Import authorized prices on the desk first.",
            self.symbol
        );
        let start = self
            .from
            .as_ref()
            .map_or(0, |a| history.partition_point(|b| b.date < *a));
        let end = self
            .through
            .as_ref()
            .map_or(history.len(), |z| history.partition_point(|b| b.date <= *z));
        ensure!(start < end, "No observed closes inside this date window.");
        // Warm-up starts within the requested window; no earlier price is
        // passed to the simulator and missing days are never synthesized.
        let rows = &history[start..end];
        let report = simulate(rows, self.strategy, &self.config)?;
        // Only a process-local cache tag. A changed date, symbol or price
        // invalidates prior recipe comparisons even with matching endpoints.
        let mut tag = DefaultHasher::new();
        self.symbol.hash(&mut tag);
        for row in rows {
            (
                &row.date,
                row.open_paise,
                row.high_paise,
                row.low_paise,
                row.close_paise,
                row.volume,
            )
                .hash(&mut tag);
        }
        Outcome::new(Report::equity(report)?, tag.finish())
    }
}

pub struct Outcome {
    pub window_tag: u64,
    pub report: Report,
    pub drawdown: Vec<f64>,
    pub fills: Vec<usize>,
    /// Indices immediately following a run of missing crypto candles.
    pub gaps: Vec<usize>,
    pub low: u128,
    pub high: u128,
    pub path: Vec<usize>,
}

impl Outcome {
    pub(super) fn new(report: Report, window_tag: u64) -> Result<Self> {
        let series = &report.result.equity;
        let hold = &report.buy_and_hold.equity;
        ensure!(
            !series.is_empty() && series.len() == hold.len(),
            "Unaligned equity histories."
        );
        let named = report.named().map(|n| &n.result.equity);
        if let Some(extra) = named {
            ensure!(
                extra.len() == series.len()
                    && series.iter().zip(extra).all(|(a, b)| a.date == b.date),
                "Named benchmark date mismatch."
            );
        }
        let mut peak = report.initial;
        let (mut low, mut high) = (peak, peak);
        let mut drawdown = Vec::with_capacity(series.len());
        for (mark, benchmark) in series.iter().zip(hold) {
            ensure!(mark.date == benchmark.date, "Benchmark date mismatch.");
            let value = mark.equity;
            peak = peak.max(value);
            low = low.min(value).min(benchmark.equity);
            high = high.max(value).max(benchmark.equity);
            drawdown.push(100. * (peak - value) as f64 / peak as f64);
        }
        if let Some(extra) = named {
            for point in extra {
                low = low.min(point.equity);
                high = high.max(point.equity);
            }
        }
        let fills = report
            .result
            .trades
            .iter()
            .map(|t| {
                series
                    .binary_search_by(|p| p.date.cmp(&t.date))
                    .ok()
                    .context("Fill missing its equity mark.")
            })
            .collect::<Result<Vec<_>>>()?;
        // Bound the number of GPUI vertices, not the backtest. Preserve both
        // equity and benchmark extrema and each bucket's worst drawdown in order.
        let n = series.len();
        let mut path = vec![0];
        let bucket = n.div_ceil(700);
        for start in (0..n).step_by(bucket) {
            let group = start..(start + bucket).min(n);
            if bucket <= 6 {
                path.extend(group);
                continue;
            }
            let mut indices = vec![
                group.clone().min_by_key(|i| series[*i].equity).unwrap(),
                group.clone().max_by_key(|i| series[*i].equity).unwrap(),
                group.clone().min_by_key(|i| hold[*i].equity).unwrap(),
                group.clone().max_by_key(|i| hold[*i].equity).unwrap(),
                group
                    .clone()
                    .min_by(|a, b| drawdown[*a].total_cmp(&drawdown[*b]))
                    .unwrap(),
                group
                    .clone()
                    .max_by(|a, b| drawdown[*a].total_cmp(&drawdown[*b]))
                    .unwrap(),
            ];
            if let Some(extra) = named {
                indices.push(group.clone().min_by_key(|i| extra[*i].equity).unwrap());
                indices.push(group.max_by_key(|i| extra[*i].equity).unwrap());
            }
            indices.sort_unstable();
            path.extend(indices);
        }
        path.push(n - 1);
        path.dedup();
        Ok(Self {
            window_tag,
            report,
            drawdown,
            fills,
            gaps: Vec::new(),
            low,
            high,
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artha_domain::Bar;
    use chrono::{Days, NaiveDate};

    fn series(n: usize) -> Vec<Bar> {
        let first = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
        (0..n)
            .map(|i| {
                let p = 12_000 + (i as i64 % 89) * 5;
                Bar {
                    instrument: "NSE:TEST".into(),
                    date: (first + Days::new(i as u64)).to_string(),
                    open_paise: p,
                    high_paise: p + 7,
                    low_paise: p - 6,
                    close_paise: p + 1,
                    volume: 100 + (i % 211) as u64,
                }
            })
            .collect()
    }

    #[test]
    fn every_available_preset_roundtrips_and_matches_the_benchmark_calendar() -> Result<()> {
        let db = Database::memory()?;
        db.import_bars(&series(512), "permitted test history")?;
        let models = Strategy::presets();
        assert!(!models.is_empty());
        for strategy in models {
            let form = Form::new("NSE:TEST", strategy);
            let experiment = form.experiment()?;
            assert_eq!(experiment.strategy, strategy);
            let out = experiment.evaluate(&db)?;
            let r = &out.report;
            assert_eq!(r.bars, 512);
            assert_eq!(r.result.equity.len(), r.buy_and_hold.equity.len());
            let worst = out.drawdown.iter().copied().fold(0.0, f64::max);
            assert!((r.result.max_drawdown_pct - worst).abs() < 1e-8);
            for (t, &index) in r.result.trades.iter().zip(&out.fills) {
                assert_eq!(t.signal_date, r.result.equity[index - 1].date);
                assert_eq!(t.date, r.result.equity[index].date);
            }
        }
        Ok(())
    }

    #[test]
    fn cash_basis_points_parameters_and_absolute_window_survive_the_ui() -> Result<()> {
        let db = Database::memory()?;
        db.load_demo()?;
        let mut form = Form::new("NSE:ALPHA", Strategy::SmaCross { fast: 5, slow: 20 });
        for (i, text) in [
            "nse:alpha",
            "2025-01-01",
            "2025-04-30",
            "25000.01",
            "7500",
            "10",
            "5",
            "3",
            "12",
        ]
        .into_iter()
        .enumerate()
        {
            form.edit(i, true, Some(text))?;
        }
        let out = form.experiment()?.evaluate(&db)?;
        let r = &out.report;
        assert_eq!(r.instrument, "NSE:ALPHA");
        assert_eq!(r.first_date, "2025-01-06");
        assert_eq!(r.last_date, "2025-04-30");
        assert_eq!(
            form.experiment()?.config,
            SimulationConfig {
                initial_cash_paise: 2_500_001,
                fee_bps: 10,
                slippage_bps: 5,
                allocation_bps: 7500,
            }
        );
        assert_eq!(
            form.experiment()?.strategy,
            Strategy::SmaCross { fast: 3, slow: 12 }
        );
        assert_eq!(r.model, "SMA Cross");
        assert!(r.buy_and_hold.fees > 0 && r.buy_and_hold.slippage > 0);
        form.edit(FROM, true, Some("2025-04-28"))?;
        assert!(
            form.experiment()?.evaluate(&db).is_err(),
            "do not warm up from earlier dates"
        );
        Ok(())
    }

    #[test]
    fn research_only_data_outside_the_window_is_still_withheld() -> Result<()> {
        let db = Database::memory()?;
        let rows = series(10);
        db.import_bars(&rows[1..], "permitted test history")?;
        let mut form = Form::new("NSE:TEST", Strategy::BuyAndHold);
        form.edit(FROM, true, Some(&rows[1].date))?;
        let experiment = form.experiment()?;
        assert_eq!(experiment.evaluate(&db)?.report.bars, 9);
        db.import_bars(&rows[..1], "nse-udiff-local:restricted")?;
        let err = experiment.evaluate(&db).err().expect("history denied");
        assert!(err.to_string().contains("not available for simulation"));
        Ok(())
    }

    #[test]
    fn invalid_inputs_never_turn_into_a_broader_window_or_default_cost() -> Result<()> {
        let mut form = Form::new("NSE:TEST", Strategy::SmaCross { fast: 5, slow: 20 });
        form.edit(FROM, true, Some("2025-03-01"))?;
        assert!(form.edit(FROM, true, Some("2025-03-01T12:00")).is_err());
        assert_eq!(form.fields[FROM].value, "2025-03-01");
        for (index, text) in [
            (0, "BTC"),
            (1, "2025-02-29"),
            (2, "2025-02-01"),
            (3, "1.001"),
            (4, "10001"),
            (5, "10000"),
            (6, ""),
            (7, "20"),
            (8, "0"),
        ] {
            let before = form.fields[index].value.clone();
            form.edit(index, true, Some(text))?;
            assert!(form.experiment().is_err(), "field {index}: {text}");
            form.edit(index, true, Some(&before))?;
        }
        assert!(form.experiment().is_ok());
        let mut at = None;
        for expected in [0, 1, 2, 7, 8, 3, 4, 5, 6, 0] {
            at = Some(form.next_input(at, false));
            assert_eq!(at, Some(expected));
        }
        assert_eq!(form.next_input(at, true), 6);
        form.change_strategy(Strategy::BuyAndHold);
        assert_eq!(form.next_input(Some(2), false), 3);
        Ok(())
    }

    #[test]
    fn long_history_limits_vertices_not_accounting_or_largest_drawdown() -> Result<()> {
        let db = Database::memory()?;
        db.import_bars(&series(8_505), "permitted test history")?;
        let form = Form::new("NSE:TEST", Strategy::BuyAndHold);
        let out = form.experiment()?.evaluate(&db)?;
        assert_eq!(out.report.result.equity.len(), 8_505);
        assert!(out.path.len() <= 4_202);
        assert_eq!(out.path.first(), Some(&0));
        assert_eq!(out.path.last(), Some(&8_504));
        assert!(out.path.windows(2).all(|p| p[0] < p[1]));
        let worst = out
            .path
            .iter()
            .map(|i| out.drawdown[*i])
            .fold(0.0, f64::max);
        assert!((worst - out.report.result.max_drawdown_pct).abs() < 1e-8);
        Ok(())
    }
}
