//! Comparative financial statements, as known by the end of an Indian civil
//! date. See STATEMENTS.md for the local CSV contract, not an exchange format.
use crate::{Scope, input};
use anyhow::{Context, Result, bail, ensure};
use artha_domain::{normalize_instrument, validate_date};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Frequency {
    Quarterly,
    Annual,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatementKind {
    IncomeStatement,
    BalanceSheet,
    CashFlow,
}

impl StatementKind {
    pub const ALL: [Self; 3] = [Self::IncomeStatement, Self::BalanceSheet, Self::CashFlow];

    pub const fn label(self) -> &'static str {
        match self {
            Self::IncomeStatement => "Income statement",
            Self::BalanceSheet => "Balance sheet",
            Self::CashFlow => "Cash flow",
        }
    }
}

/// Input and display scales only. All returned amounts are signed integer paise.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Unit {
    Inr,
    Lakh,
    Crore,
}

impl Unit {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Inr => "INR",
            Self::Lakh => "INR lakh",
            Self::Crore => "INR crore",
        }
    }

    // Number of decimal places needed to represent one paise.
    const fn decimals(self) -> u32 {
        match self {
            Self::Inr => 2,
            Self::Lakh => 7,
            Self::Crore => 9,
        }
    }

    /// Exact, ungrouped, with at least two decimal places. No unit suffix.
    pub fn format(self, paise: i64) -> String {
        let amount = paise.unsigned_abs();
        let scale = 10_u64.pow(self.decimals());
        let width = self.decimals() as usize;
        let sign = if paise < 0 { "-" } else { "" };
        let mut fraction = format!("{:0width$}", amount % scale);
        while fraction.len() > 2 && fraction.ends_with('0') {
            fraction.pop();
        }
        format!("{sign}{}.{fraction}", amount / scale)
    }

    fn parse(self, text: &str) -> Result<Option<i64>> {
        if text.is_empty() {
            return Ok(None);
        }
        let unsigned = text.strip_prefix('-').unwrap_or(text);
        let (whole, frac) = unsigned.split_once('.').unwrap_or((unsigned, "0"));
        let digits = self.decimals();
        ensure!(
            !whole.is_empty()
                && whole.bytes().all(|b| b.is_ascii_digit())
                && (1..=digits as usize).contains(&frac.len())
                && frac.bytes().all(|b| b.is_ascii_digit()),
            "expected a signed decimal in {} with at most {digits} fractional places",
            self.label()
        );
        // The largest accepted unit is a crore; u64 * 10^9 fits i128.
        let amount = i128::from(whole.parse::<u64>()?) * 10_i128.pow(digits)
            + frac.parse::<i128>()? * 10_i128.pow(digits - frac.len() as u32);
        let signed = if text.starts_with('-') {
            -amount
        } else {
            amount
        };
        Ok(Some(
            i64::try_from(signed).context("amount exceeds signed 64-bit paise")?,
        ))
    }
}

/// One column of the comparison. Source, input unit and version all belong to
/// that column. The quarter number is supplied explicitly, never inferred.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Period {
    pub label: String,
    pub quarter: Option<u8>,
    pub period_start: String,
    pub period_end: String,
    pub fiscal_year_end: String,
    pub filed_on: String,
    pub restated: bool,
    pub unit: Unit,
    pub source: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Financials {
    pub instrument: String,
    pub as_of: String,
    pub scope: Scope,
    pub frequency: Frequency,
    /// Most recent period end first. Empty if there is no eligible filing.
    pub periods: Vec<Period>,
    pub statements: [Statement; 3],
}

impl Financials {
    pub fn statement(&self, kind: StatementKind) -> &Statement {
        &self.statements[kind as usize]
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Statement {
    pub kind: StatementKind,
    /// Per period, does the file supply at least one line of this statement?
    pub available: Vec<bool>,
    pub lines: Vec<Line>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Line {
    pub id: LineId,
    pub label: &'static str,
    /// One value per period. None means not supplied, including a missing statement.
    pub values_paise: Vec<Option<i64>>,
}

// One source of truth for column order, CSV names, stable JSON IDs and labels.
macro_rules! lines {
    ($($kind:ident { $($variant:ident: $name:literal => $label:literal),+ $(,)? })+) => {
        #[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize)]
        pub enum LineId {
            $($(#[serde(rename = $name)] $variant,)+)+
        }

        impl LineId {
            pub const fn as_str(self) -> &'static str {
                match self { $($(Self::$variant => $name,)+)+ }
            }
            pub const fn label(self) -> &'static str {
                match self { $($(Self::$variant => $label,)+)+ }
            }
            pub const fn kind(self) -> StatementKind {
                match self { $($(Self::$variant => StatementKind::$kind,)+)+ }
            }
        }

        const LINES: &[LineId] = &[$($(LineId::$variant,)+)+];
        const HEADER: &str = concat!(
            "instrument,period_start,period_end,fiscal_year_end,period,scope,filed_on,version,unit",
            $($( ",", $name, )+)+
            ",source"
        );
    }
}

lines! {
    IncomeStatement {
        Revenue: "revenue" => "Revenue from operations",
        OtherIncome: "other_income" => "Other income",
        TotalIncome: "total_income" => "Total income",
        TotalExpenses: "total_expenses" => "Total expenses",
        FinanceCosts: "finance_costs" => "Finance costs",
        Depreciation: "depreciation" => "Depreciation and amortisation",
        OperatingProfit: "operating_profit" => "Operating profit",
        ProfitBeforeTax: "profit_before_tax" => "Profit before tax",
        TaxExpense: "tax_expense" => "Tax expense",
        NetProfit: "net_profit" => "Profit after tax",
        TotalComprehensiveIncome: "total_comprehensive_income" => "Total comprehensive income",
    }
    BalanceSheet {
        CashAndEquivalents: "cash_and_equivalents" => "Cash and cash equivalents",
        CurrentAssets: "current_assets" => "Current assets",
        NonCurrentAssets: "non_current_assets" => "Non-current assets",
        TotalAssets: "total_assets" => "Total assets",
        Borrowings: "borrowings" => "Borrowings",
        CurrentLiabilities: "current_liabilities" => "Current liabilities",
        NonCurrentLiabilities: "non_current_liabilities" => "Non-current liabilities",
        TotalLiabilities: "total_liabilities" => "Total liabilities",
        Equity: "equity" => "Total equity",
        EquityAndLiabilities: "equity_and_liabilities" => "Equity and liabilities",
    }
    CashFlow {
        OperatingCashFlow: "operating_cash_flow" => "Operating cash flow",
        InvestingCashFlow: "investing_cash_flow" => "Investing cash flow",
        FinancingCashFlow: "financing_cash_flow" => "Financing cash flow",
        NetChangeInCash: "net_change_in_cash" => "Net change in cash",
        ExchangeRateEffect: "exchange_rate_effect" => "Exchange rate effect",
        OpeningCash: "opening_cash" => "Opening cash and equivalents",
        ClosingCash: "closing_cash" => "Closing cash and equivalents",
    }
}

/// Read an authorized local file. A later version replaces the entire filing;
/// values are never carried forward, synthesized or looked up elsewhere.
pub fn financials(
    path: impl AsRef<Path>,
    instrument: &str,
    as_of: &str,
    scope: Scope,
    frequency: Frequency,
) -> Result<Financials> {
    financials_csv(
        &input::read(path.as_ref())?,
        instrument,
        as_of,
        scope,
        frequency,
    )
}

/// In-memory equivalent for a bundled synthetic demo or a caller-owned buffer.
/// Validate every record before filtering, including later and unrelated rows.
pub fn financials_csv(
    text: &str,
    instrument: &str,
    as_of: &str,
    scope: Scope,
    frequency: Frequency,
) -> Result<Financials> {
    ensure!(text.len() <= 8 * 1024 * 1024, "research CSV exceeds 8 MiB");
    let instrument = normalize_instrument(instrument)?;
    validate_date(as_of)?;
    let mut rows = input::snapshot(text, HEADER, as_of, filing)?;
    rows.retain(|row| {
        row.instrument == instrument && row.scope == scope && row.frequency == frequency
    });
    let statements = StatementKind::ALL.map(|kind| {
        let lines: Vec<_> = LINES
            .iter()
            .copied()
            .filter(|id| id.kind() == kind)
            .map(|id| Line {
                id,
                label: id.label(),
                values_paise: rows.iter().map(|row| row.values[id as usize]).collect(),
            })
            .collect();
        let available = (0..rows.len())
            .map(|i| lines.iter().any(|line| line.values_paise[i].is_some()))
            .collect();
        Statement {
            kind,
            available,
            lines,
        }
    });
    Ok(Financials {
        instrument,
        as_of: as_of.to_owned(),
        scope,
        frequency,
        periods: rows.into_iter().map(|row| row.period).collect(),
        statements,
    })
}

type Key = (String, Scope, Frequency, String);

struct Filing {
    instrument: String,
    scope: Scope,
    frequency: Frequency,
    period: Period,
    values: [Option<i64>; LINES.len()],
}

fn filing(fields: [String; LINES.len() + 10]) -> Result<(Key, String, Filing)> {
    let [
        symbol,
        period_start,
        period_end,
        fiscal_year_end,
        period,
        scope,
        filed_on,
        version,
        unit,
        amounts @ ..,
        source,
    ] = fields;
    let instrument = normalize_instrument(&symbol)?;
    let scope = match scope.as_str() {
        "standalone" => Scope::Standalone,
        "consolidated" => Scope::Consolidated,
        _ => bail!("scope must be standalone or consolidated"),
    };
    let restated = match version.as_str() {
        "original" => false,
        "restated" => true,
        _ => bail!("version must be original or restated"),
    };
    let unit = match unit.as_str() {
        "inr" => Unit::Inr,
        "lakh" => Unit::Lakh,
        "crore" => Unit::Crore,
        _ => bail!("unit must be inr, lakh or crore"),
    };
    input::label(&source).context("invalid source")?;
    let quarter = match period.as_str() {
        "annual" => None,
        "q1" => Some(1),
        "q2" => Some(2),
        "q3" => Some(3),
        "q4" => Some(4),
        _ => bail!("period must be annual, q1, q2, q3 or q4"),
    };
    let start = month(&period_start, false).context("invalid period_start")?;
    let end = month(&period_end, true).context("invalid period_end")?;
    let fy = month(&fiscal_year_end, true).context("invalid fiscal_year_end")?;
    ensure!(period_end <= filed_on, "expected period_end <= filed_on");
    let year = &fiscal_year_end[..4];
    let (frequency, label) = if let Some(q) = quarter {
        ensure!(
            start + 2 == end && end + 3 * u32::from(4 - q) == fy,
            "expected a discrete three-month quarter matching fiscal_year_end"
        );
        (Frequency::Quarterly, format!("Q{q} FY{year}"))
    } else {
        ensure!(
            start + 11 == end && end == fy,
            "expected a full twelve-month year ending on fiscal_year_end"
        );
        (Frequency::Annual, format!("FY{year}"))
    };

    let mut values = [None; LINES.len()];
    for (id, text) in LINES.iter().zip(amounts) {
        values[*id as usize] = unit
            .parse(&text)
            .with_context(|| format!("invalid {}", id.as_str()))?;
    }
    ensure!(
        values.iter().any(Option::is_some),
        "expected at least one reported amount"
    );

    // A discrete quarter and full year may end on the same day. For either
    // frequency the inclusive start is fixed by its end and duration.
    let key = (instrument.clone(), scope, frequency, period_end.clone());
    let period = Period {
        label,
        quarter,
        period_start,
        period_end,
        fiscal_year_end,
        filed_on: filed_on.clone(),
        restated,
        unit,
        source,
    };
    Ok((
        key,
        filed_on,
        Filing {
            instrument,
            scope,
            frequency,
            period,
            values,
        },
    ))
}

// ISO validation handles leap years. Count full months, not a guessed day count.
fn month(date: &str, end: bool) -> Result<u32> {
    validate_date(date)?;
    if end {
        let next_day = date[8..].parse::<u32>()? + 1;
        ensure!(
            validate_date(&format!("{}{:02}", &date[..8], next_day)).is_err(),
            "expected last day of month"
        );
    } else {
        ensure!(date.ends_with("-01"), "expected first day of month");
    }
    Ok(date[..4].parse::<u32>()? * 12 + date[5..7].parse::<u32>()?)
}
