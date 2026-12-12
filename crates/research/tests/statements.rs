use artha_research::{
    Scope::{Consolidated, Standalone},
    statements::{
        Financials,
        Frequency::{Annual, Quarterly},
        LineId, StatementKind, Unit, financials, financials_csv,
    },
};
use std::collections::HashSet;

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/statements.csv");
const CSV: &str = include_str!("../fixtures/statements.csv");

fn value(view: &Financials, id: LineId, index: usize) -> Option<i64> {
    view.statement(id.kind())
        .lines
        .iter()
        .find(|line| line.id == id)
        .unwrap()
        .values_paise[index]
}

// Small synthetic filings: fields not named explicitly stay blank.
fn row(changes: &[(&str, &str)]) -> String {
    let fields = CSV.lines().next().unwrap().split(',').collect::<Vec<_>>();
    let mut row = vec![""; fields.len()];
    for (key, val) in [
        ("instrument", "NSE:A"),
        ("period_start", "2025-04-01"),
        ("period_end", "2025-06-30"),
        ("fiscal_year_end", "2026-03-31"),
        ("period", "q1"),
        ("scope", "consolidated"),
        ("filed_on", "2025-08-10"),
        ("version", "original"),
        ("unit", "inr"),
        ("revenue", "1"),
        ("source", "Synthetic"),
    ]
    .iter()
    .chain(changes)
    {
        row[fields.iter().position(|f| f == key).unwrap()] = val;
    }
    row.join(",")
}

fn csv(body: &str) -> String {
    format!("\u{feff}{}\r\n{body}\r\n", CSV.lines().next().unwrap())
}

#[test]
fn latest_visible_version_replaces_the_whole_column_not_just_nonblank_values() {
    let compare =
        |cutoff| financials(PATH, " nse:alpha ", cutoff, Consolidated, Quarterly).unwrap();
    let prior = compare("2025-08-09");
    let initial = compare("2025-08-10");
    let revised = compare("2025-09-01");
    assert_eq!(initial.instrument, "NSE:ALPHA");
    assert_eq!(initial.periods[0].label, "Q1 FY2026");
    assert_eq!(initial.periods[0].quarter, Some(1));
    assert_eq!(initial.periods[0].fiscal_year_end, "2026-03-31");
    assert_eq!(prior.periods, initial.periods[1..]);
    assert_eq!(initial.periods[1..], revised.periods[1..]);
    assert_eq!(initial.periods[0].filed_on, "2025-08-10");
    assert!(!initial.periods[0].restated);
    assert_eq!(revised.periods[0].filed_on, "2025-09-01");
    assert!(revised.periods[0].restated);
    assert_eq!(revised.periods[0].source, "Synthetic ALPHA correction");
    assert_eq!(value(&initial, LineId::Revenue, 0), Some(1_200_000_000));
    assert_eq!(value(&initial, LineId::NetProfit, 0), Some(120_000_000));
    assert_eq!(value(&revised, LineId::NetProfit, 0), Some(90_000_000));
    assert_eq!(value(&revised, LineId::OtherIncome, 0), None);
    assert!(initial.statement(StatementKind::CashFlow).available[0]);
    assert!(!revised.statement(StatementKind::CashFlow).available[0]);
    assert_eq!(value(&revised, LineId::OperatingCashFlow, 0), None);
    let mut lines = CSV.lines();
    let header = lines.next().unwrap();
    let reversed = format!("{header}\n{}", lines.rev().collect::<Vec<_>>().join("\n"));
    assert_eq!(
        revised,
        financials_csv(
            &reversed,
            "NSE:ALPHA",
            "2025-09-01",
            Consolidated,
            Quarterly
        )
        .unwrap()
    );
}

#[test]
fn quarter_and_annual_with_same_end_and_publication_date_never_merge_or_mix_scope() {
    let query = |scope, freq| financials(PATH, "NSE:ALPHA", "2025-05-10", scope, freq).unwrap();
    let quarter = query(Consolidated, Quarterly);
    let year = query(Consolidated, Annual);
    let solo = query(Standalone, Quarterly);
    assert_eq!(quarter.periods[0].period_end, year.periods[0].period_end);
    assert_eq!(quarter.periods[0].filed_on, year.periods[0].filed_on);
    assert_eq!(quarter.periods[0].label, "Q4 FY2025");
    assert_eq!(year.periods[0].label, "FY2025");
    assert_eq!(year.periods[0].quarter, None);
    assert_eq!(quarter.periods[0].unit, Unit::Lakh);
    assert_eq!(year.periods[0].unit, Unit::Crore);
    assert_eq!(value(&quarter, LineId::Revenue, 0), Some(1_000_000_000));
    assert_eq!(value(&quarter, LineId::NetProfit, 0), Some(-50_000_000));
    assert_eq!(value(&solo, LineId::Revenue, 0), Some(800_000_000));
    assert_eq!(value(&year, LineId::Revenue, 0), Some(3_990_000_000));
    assert_eq!(value(&year, LineId::TotalAssets, 0), Some(1_090_000_000));
    assert_eq!(
        value(&year, LineId::OperatingCashFlow, 0),
        Some(302_500_000)
    );
    assert_eq!(
        value(&year, LineId::InvestingCashFlow, 0),
        Some(-170_000_000)
    );
    assert_eq!(
        value(&year, LineId::FinancingCashFlow, 0),
        Some(-119_200_000)
    );
}

#[test]
fn statement_ids_and_missingness_align_across_every_demo_symbol_and_period() {
    for symbol in ["NSE:ALPHA", "NSE:BETA", "NSE:GAMMA", "BSE:900001"] {
        for scope in [Standalone, Consolidated] {
            for frequency in [Quarterly, Annual] {
                let view = financials(PATH, symbol, "2025-05-09", scope, frequency).unwrap();
                assert!(view.periods.len() >= 3);
                assert!(
                    view.periods
                        .windows(2)
                        .all(|p| p[0].period_end > p[1].period_end)
                );
                let mut ids = HashSet::new();
                for kind in StatementKind::ALL {
                    let statement = view.statement(kind);
                    assert_eq!(statement.kind, kind);
                    assert_eq!(statement.available.len(), view.periods.len());
                    for line in &statement.lines {
                        assert_eq!(line.id.kind(), kind);
                        assert_eq!(line.label, line.id.label());
                        assert!(ids.insert(line.id.as_str()));
                        assert_eq!(serde_json::to_value(line.id).unwrap(), line.id.as_str());
                        assert_eq!(line.values_paise.len(), view.periods.len());
                    }
                    for (i, present) in statement.available.iter().enumerate() {
                        assert_eq!(
                            *present,
                            statement.lines.iter().any(|l| l.values_paise[i].is_some())
                        );
                    }
                }
                assert_eq!(ids.len(), 28);
            }
        }
    }
}

#[test]
fn zero_and_loss_are_not_missing_and_no_eligible_period_is_not_a_zero_statement() {
    let report = financials(PATH, "BSE:900001", "2025-08-12", Standalone, Quarterly).unwrap();
    assert_eq!(value(&report, LineId::Revenue, 0), Some(0));
    assert_eq!(value(&report, LineId::NetProfit, 0), Some(-9_000_000));
    assert_eq!(value(&report, LineId::Equity, 0), Some(-10_000_000));
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["scope"], "standalone");
    assert_eq!(json["frequency"], "quarterly");
    assert_eq!(json["statements"][0]["lines"][0]["values_paise"][0], 0);
    assert_eq!(json["statements"][2]["kind"], "cash_flow");
    assert_eq!(json["statements"][2]["available"][0], false);
    assert!(json["statements"][2]["lines"][0]["values_paise"][0].is_null());
    let report = financials(PATH, "NSE:ALPHA", "2021-01-01", Consolidated, Annual).unwrap();
    assert!(report.periods.is_empty());
    assert!(
        report
            .statements
            .iter()
            .all(|s| s.available.is_empty() && s.lines.iter().all(|l| l.values_paise.is_empty()))
    );
    let only_zero = csv(&row(&[("revenue", ""), ("closing_cash", "0")]));
    let report =
        financials_csv(&only_zero, "NSE:A", "2025-08-10", Consolidated, Quarterly).unwrap();
    assert_eq!(report.statement(StatementKind::CashFlow).available, [true]);
    assert_eq!(
        report.statement(StatementKind::IncomeStatement).available,
        [false]
    );
    assert_eq!(value(&report, LineId::OpeningCash, 0), None);
}

#[test]
fn exact_scale_roundtrips_signed_extremes_and_numbers_above_double_precision() {
    for (unit, name, exact) in [
        (Unit::Inr, "inr", "90071992547409.93"),
        (Unit::Lakh, "lakh", "900719925.4740993"),
        (Unit::Crore, "crore", "9007199.254740993"),
    ] {
        assert_eq!(unit.format(9_007_199_254_740_993), exact);
        for n in [i64::MIN, -1, 0, 1, 10, 100, 9_007_199_254_740_993, i64::MAX] {
            let raw = csv(&row(&[("unit", name), ("revenue", &unit.format(n))]));
            let view =
                financials_csv(&raw, "NSE:A", "2025-08-10", Consolidated, Quarterly).unwrap();
            assert_eq!(view.periods[0].unit, unit);
            assert_eq!(value(&view, LineId::Revenue, 0), Some(n));
        }
    }
    assert_eq!(Unit::Crore.format(1_200_000_000), "1.20");
    assert_eq!(Unit::Lakh.format(-1), "-0.0000001");
}

#[test]
fn non_march_reporting_year_and_leap_month_require_explicit_consistent_dates() {
    let raw = csv(&row(&[
        ("period_start", "2023-12-01"),
        ("period_end", "2024-02-29"),
        ("fiscal_year_end", "2024-11-30"),
        ("filed_on", "2024-03-15"),
        ("source", "\"Synthetic, \"\"Q1\"\" नतीजे\""),
    ]));
    let report = financials_csv(&raw, "NSE:A", "2024-03-15", Consolidated, Quarterly).unwrap();
    assert_eq!(report.periods[0].label, "Q1 FY2024");
    assert_eq!(report.periods[0].source, "Synthetic, \"Q1\" नतीजे");
    assert_eq!(report.periods[0].fiscal_year_end, "2024-11-30");
    assert!(
        financials_csv(
            &raw.replace("02-29", "02-28"),
            "NSE:A",
            "2024-03-15",
            Consolidated,
            Quarterly
        )
        .is_err()
    );
}

#[test]
fn same_day_revisions_are_ambiguous_even_for_a_future_or_hidden_symbol() {
    let duplicate = row(&[("instrument", "nse:a"), ("version", "restated")]);
    let raw = csv(&format!("{}\n{duplicate}", row(&[])));
    let err = financials_csv(&raw, "NSE:OTHER", "2020-01-01", Standalone, Annual).unwrap_err();
    assert!(format!("{err:#}").contains("ambiguous same-day revision"));
}

#[test]
fn malformed_hidden_rows_fail_before_filtering() {
    for bad in [
        row(&[("instrument", "BSE:1")]),
        row(&[("scope", "unknown")]),
        row(&[("version", "forecast")]),
        row(&[("period", "quarterly")]),
        row(&[("period", "annual")]),
        row(&[("period", "q4")]),
        row(&[
            ("period", "q2"),
            ("period_end", "2025-09-30"),
            ("filed_on", "2025-10-31"),
        ]),
        row(&[("period_start", "2025-04-02")]),
        row(&[("period_end", "2025-06-29")]),
        row(&[("fiscal_year_end", "2026-03-30")]),
        row(&[("filed_on", "2025-06-29")]),
        row(&[("filed_on", "2025-02-29")]),
        row(&[("source", "")]),
        row(&[("source", &"x".repeat(257))]),
        row(&[("unit", "usd")]),
        row(&[("unit", "crore"), ("revenue", "0.0000000001")]),
        row(&[("unit", "lakh"), ("revenue", "0.00000001")]),
        row(&[("unit", "crore"), ("revenue", "9223372036.854775808")]),
        row(&[("revenue", "92233720368547758.08")]),
        row(&[("revenue", "-92233720368547758.09")]),
        row(&[("revenue", "")]),
        row(&[("revenue", "1.001")]),
        row(&[("net_profit", "- 1")]),
        row(&[("net_profit", "NaN")]),
        row(&[("net_profit", "1e3")]),
        row(&[("net_profit", "+1")]),
        row(&[("net_profit", "\"1,000\"")]),
        row(&[("net_profit", "--1")]),
        row(&[("net_profit", ".50")]),
        row(&[("net_profit", "1.")]),
    ] {
        let raw = csv(&format!("{}\n{bad}", row(&[("instrument", "NSE:VALID")])));
        let err = financials_csv(&raw, "NSE:OTHER", "2020-01-01", Standalone, Annual).unwrap_err();
        assert!(err.to_string().contains("line 3"), "{err:#}");
    }
}

#[test]
fn rejects_wrong_file_wrong_query_and_excess_input() {
    for raw in [
        "",
        "invalid",
        include_str!("../fixtures/fundamentals.csv"),
        &"a".repeat(8 * 1024 * 1024 + 1),
    ] {
        assert!(financials_csv(raw, "NSE:A", "2025-08-10", Consolidated, Quarterly).is_err());
    }
    assert!(financials(".", "NSE:A", "2025-08-10", Consolidated, Quarterly).is_err());
    assert!(financials(PATH, "A", "2025-08-10", Consolidated, Quarterly).is_err());
    assert!(financials(PATH, "NSE:A", "2025-02-29", Consolidated, Quarterly).is_err());
}

#[test]
fn overlapping_demo_fields_match_the_existing_fundamentals_reader() {
    let compact = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fundamentals.csv");
    for (symbol, scope) in [("NSE:ALPHA", Consolidated), ("BSE:900001", Standalone)] {
        for cutoff in ["2025-08-15", "2025-09-01"] {
            let rows = artha_research::fundamentals(compact, symbol, cutoff).unwrap();
            let report = financials(PATH, symbol, cutoff, scope, Quarterly).unwrap();
            for (i, row) in rows.iter().enumerate() {
                assert_eq!(report.periods[i].period_end, row.period_end);
                assert_eq!(report.periods[i].filed_on, row.filed_on);
                assert_eq!(value(&report, LineId::Revenue, i), row.revenue_paise);
                assert_eq!(value(&report, LineId::NetProfit, i), row.net_profit_paise);
                assert_eq!(value(&report, LineId::Equity, i), row.equity_paise);
                assert_eq!(value(&report, LineId::Borrowings, i), row.debt_paise);
            }
        }
    }
}
