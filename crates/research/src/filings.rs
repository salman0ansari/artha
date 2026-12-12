use crate::input;
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{normalize_instrument, parse_inr, validate_date};
use serde::Serialize;
use std::path::Path;

const HEADER: &str = "instrument,period_start,period_end,scope,filed_on,revenue_inr,net_profit_inr,debt_inr,equity_inr,current_assets_inr,current_liabilities_inr,source";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    Standalone,
    Consolidated,
}

/// One complete filing version. Balances are at period_end; revenue and
/// profit span the inclusive reporting interval. Amounts are exact paise.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fundamental {
    pub instrument: String,
    pub period_start: String,
    pub period_end: String,
    pub scope: Scope,
    pub filed_on: String,
    pub source: String,
    pub revenue_paise: Option<i64>,
    pub net_profit_paise: Option<i64>,
    pub debt_paise: Option<i64>,
    pub equity_paise: Option<i64>,
    pub current_assets_paise: Option<i64>,
    pub current_liabilities_paise: Option<i64>,
    pub net_margin_pct: Option<f64>,
    pub debt_to_equity: Option<f64>,
    pub current_ratio: Option<f64>,
}

/// Latest filing known **by end of as_of** per reporting interval and scope.
/// Newest period ends first; a later revision replaces rather than fills in
/// the earlier record. An empty vector means no matching visible filing.
pub fn fundamentals(
    path: impl AsRef<Path>,
    instrument: &str,
    as_of: &str,
) -> Result<Vec<Fundamental>> {
    let instrument = normalize_instrument(instrument)?;
    validate_date(as_of)?;
    let raw = input::read(path.as_ref())?;
    let mut rows = input::snapshot(&raw, HEADER, as_of, filing)?;
    rows.retain(|row| row.instrument == instrument);
    Ok(rows)
}

// Key order determines output order. Never collapse a quarter into an annual
// period ending on the same day, or mix standalone and consolidated figures.
type Key = (String, String, String, Scope);

fn filing(fields: [String; 12]) -> Result<(Key, String, Fundamental)> {
    let [
        symbol,
        period_start,
        period_end,
        scope,
        filed_on,
        revenue,
        profit,
        debt,
        equity,
        assets,
        liabilities,
        source,
    ] = fields;
    let instrument = normalize_instrument(&symbol)?;
    validate_date(&period_start).context("invalid period_start")?;
    validate_date(&period_end).context("invalid period_end")?;
    ensure!(
        period_start <= period_end && period_end <= filed_on,
        "expected period_start <= period_end <= filed_on"
    );
    let scope = match scope.as_str() {
        "standalone" => Scope::Standalone,
        "consolidated" => Scope::Consolidated,
        _ => bail!("scope must be standalone or consolidated"),
    };
    input::label(&source).context("invalid source")?;

    let revenue_paise = amount(&revenue, false).context("invalid revenue_inr")?;
    let net_profit_paise = amount(&profit, true).context("invalid net_profit_inr")?;
    let debt_paise = amount(&debt, false).context("invalid debt_inr")?;
    let equity_paise = amount(&equity, true).context("invalid equity_inr")?;
    let current_assets_paise = amount(&assets, false).context("invalid current_assets_inr")?;
    let current_liabilities_paise =
        amount(&liabilities, false).context("invalid current_liabilities_inr")?;
    ensure!(
        [
            revenue_paise,
            net_profit_paise,
            debt_paise,
            equity_paise,
            current_assets_paise,
            current_liabilities_paise
        ]
        .iter()
        .any(Option::is_some),
        "expected at least one reported amount"
    );

    let key = (
        instrument.clone(),
        period_end.clone(),
        period_start.clone(),
        scope,
    );
    Ok((
        key,
        filed_on.clone(),
        Fundamental {
            instrument,
            period_start,
            period_end,
            scope,
            filed_on,
            source,
            revenue_paise,
            net_profit_paise,
            debt_paise,
            equity_paise,
            current_assets_paise,
            current_liabilities_paise,
            net_margin_pct: ratio(net_profit_paise, revenue_paise).map(|v| v * 100.0),
            debt_to_equity: ratio(debt_paise, equity_paise),
            current_ratio: ratio(current_assets_paise, current_liabilities_paise),
        },
    ))
}

fn amount(value: &str, signed: bool) -> Result<Option<i64>> {
    if value.is_empty() {
        return Ok(None);
    }
    if signed && let Some(magnitude) = value.strip_prefix('-') {
        ensure!(magnitude == magnitude.trim(), "space after minus sign");
        return Ok(Some(-parse_inr(magnitude)?));
    }
    Ok(Some(parse_inr(value)?))
}

// A zero numerator is meaningful. No ratio for negative equity or for any
// missing operand or zero denominator. Only derived ratios use floating point.
fn ratio(numerator: Option<i64>, denominator: Option<i64>) -> Option<f64> {
    let d = denominator.filter(|d| *d > 0)?;
    Some(numerator? as f64 / d as f64)
}
