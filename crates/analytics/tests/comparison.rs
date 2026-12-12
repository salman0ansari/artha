//! Invented observations only. Peer selection is independent of quote coverage.
use artha_analytics::{EndpointStatus, PeriodComparison, compare_period};
use artha_domain::Bar;

const FROM: &str = "2025-01-02";
const THROUGH: &str = "2025-01-09";
const BENCH: &str = "NSE:REFERENCE";

fn bar(instrument: &str, date: &str, close: i64) -> Bar {
    Bar {
        instrument: instrument.to_owned(),
        date: date.to_owned(),
        open_paise: close,
        high_paise: close,
        low_paise: close,
        close_paise: close,
        volume: 50,
    }
}

fn pair(key: &str, start: i64, end: i64) -> [Bar; 2] {
    [bar(key, FROM, start), bar(key, THROUGH, end)]
}

fn compare(bars: &[Bar], keys: &[&str]) -> PeriodComparison {
    let peers: Vec<_> = keys.iter().map(|s| s.to_string()).collect();
    compare_period(bars, &peers, BENCH, FROM, THROUGH).unwrap()
}

fn near(actual: Option<f64>, expected: f64) {
    let value = actual.unwrap();
    assert!((value - expected).abs() < 1e-10, "{value} != {expected}");
}

#[test]
fn rank_named_peers_by_price_return_and_distinguish_spreads_from_relative_growth() {
    let mut bars = [
        pair(BENCH, 10_000, 10_500),
        pair("NSE:Z", 20_000, 21_600),
        pair("NSE:A", 10_000, 10_800),
        pair("BSE:900001", 100, 94),
        pair("NSE:FLAT", 1, 1),
    ]
    .concat();
    let result = compare(&bars, &["nse:z", " BSE:900001 ", "NSE:A", "NSE:FLAT"]);
    assert_eq!(result.from, FROM);
    assert_eq!(result.through, THROUGH);
    assert_eq!(result.benchmark.instrument, BENCH);
    assert_eq!(result.benchmark.status, EndpointStatus::Complete);
    near(result.benchmark.return_pct, 5.);
    assert_eq!(result.complete, 4);
    let order: Vec<_> = result
        .rows
        .iter()
        .map(|r| (r.observation.instrument.as_str(), r.rank))
        .collect();
    assert_eq!(
        order,
        [
            ("NSE:A", Some(1)),
            ("NSE:Z", Some(1)),
            ("NSE:FLAT", Some(3)),
            ("BSE:900001", Some(4))
        ]
    );
    let winner = &result.rows[0];
    near(winner.observation.return_pct, 8.);
    near(winner.excess_return_pp, 3.);
    near(winner.relative_return_pct, 100. * 3. / 105.);

    let flat = &result.rows[2];
    near(flat.observation.return_pct, 0.);
    near(flat.excess_return_pp, -5.);
    near(flat.relative_return_pct, -100. * 5. / 105.);
    let last = &result.rows[3];
    near(last.observation.return_pct, -6.);
    near(last.excess_return_pp, -11.);
    near(last.relative_return_pct, -100. * 11. / 105.);

    bars.reverse();
    assert_eq!(
        result,
        compare(&bars, &["NSE:A", "NSE:FLAT", "NSE:Z", "BSE:900001"])
    );
}

#[test]
fn missing_endpoints_remain_visible_without_fallback_or_lookahead() {
    let mut bars = [pair(BENCH, 100, 101), pair("NSE:COMPLETE", 200, 201)].concat();
    bars.extend([
        bar("NSE:END", THROUGH, 105),
        bar("NSE:START", FROM, 67),
        bar("NSE:NEITHER", "2025-01-06", 174),
    ]);
    let peers = ["NSE:START", "NSE:NEITHER", "NSE:END", "NSE:COMPLETE"];
    let before = compare(&bars, &peers);
    bars.extend([
        bar("NSE:END", "2025-01-01", 100),
        bar("NSE:START", "2025-01-08", 250),
        bar("NSE:NEITHER", "2025-01-10", 173),
        bar(BENCH, "2025-01-10", 1),
        bar("NSE:COMPLETE", "2025-01-10", i64::MAX),
    ]);
    bars.extend(pair("NSE:UNREQUESTED", 1, 500));
    let report = compare(&bars, &peers);
    assert_eq!(before, report);
    assert_eq!(report.rows.len(), 4);
    assert_eq!(report.complete, 1);
    let rows = &report.rows;
    assert_eq!(rows[0].rank, Some(1));
    for row in &rows[1..] {
        assert!(row.rank.is_none() && row.observation.return_pct.is_none());
        assert!(row.relative_return_pct.is_none() && row.excess_return_pp.is_none());
    }
    assert_eq!(rows[1].observation.status, EndpointStatus::MissingStart);
    assert_eq!(rows[1].observation.end_close_paise, Some(105));
    assert_eq!(rows[2].observation.status, EndpointStatus::MissingBoth);
    assert_eq!(rows[3].observation.status, EndpointStatus::MissingEnd);
    assert_eq!(rows[3].observation.start_close_paise, Some(67));
}

#[test]
fn a_missing_benchmark_only_suppresses_benchmark_dependent_values() {
    for (observed, status) in [
        (None, EndpointStatus::MissingBoth),
        (Some(FROM), EndpointStatus::MissingEnd),
        (Some(THROUGH), EndpointStatus::MissingStart),
    ] {
        let mut bars = pair("NSE:PEER", 100, 104).to_vec();
        if let Some(date) = observed {
            bars.push(bar(BENCH, date, 77));
        }
        let result = compare(&bars, &["NSE:PEER"]);
        assert_eq!(result.complete, 1);
        assert_eq!(result.benchmark.status, status);
        assert_eq!(result.benchmark.return_pct, None);
        let peer = &result.rows[0];
        assert_eq!(peer.rank, Some(1));
        near(peer.observation.return_pct, 4.);
        assert_eq!(peer.relative_return_pct, None);
        assert_eq!(peer.excess_return_pp, None);
    }
    let empty = compare(&[], &["NSE:MISSING"]);
    assert_eq!(empty.complete, 0);
    assert_eq!(
        empty.rows[0].observation.status,
        EndpointStatus::MissingBoth
    );
    assert_eq!(empty.rows[0].rank, None);
}

#[test]
fn integer_cross_products_keep_one_paisa_differences_and_true_ties() {
    let max = i64::MAX;
    let bars = [
        pair(BENCH, 1, max - 1),
        pair("NSE:A", 1, max - 1),
        pair("NSE:Z", 1, max),
        pair("NSE:TINY", max - 1, max),
    ]
    .concat();
    let result = compare(&bars, &["NSE:A", "NSE:Z", "NSE:TINY"]);
    let first = &result.rows[0];
    let second = &result.rows[1];
    assert_eq!(first.observation.return_pct, second.observation.return_pct);
    assert_eq!(first.observation.instrument, "NSE:Z");
    assert_eq!(first.rank, Some(1));
    assert_eq!(second.rank, Some(2));
    assert_eq!(first.excess_return_pp, Some(100.));
    assert!(first.relative_return_pct.unwrap() > 0.);
    assert_eq!(second.excess_return_pp, Some(0.));
    assert_eq!(second.relative_return_pct, Some(0.));
    assert!(result.rows[2].observation.return_pct.unwrap() > 0.);
}

#[test]
fn both_ratio_denominators_stay_finite_even_at_opposite_storage_extremes() {
    for (start, end) in [(1, i64::MAX), (i64::MAX, 1)] {
        let bars = [pair(BENCH, end, start), pair("NSE:PEER", start, end)].concat();
        let result = compare(&bars, &["NSE:PEER"]);
        let row = &result.rows[0];
        for n in [
            row.excess_return_pp,
            row.relative_return_pct,
            row.observation.return_pct,
        ] {
            let n = n.unwrap();
            assert!(n.is_finite());
            assert_eq!(n.is_sign_positive(), end > start);
        }
    }
    let max = i64::MAX;
    let almost_equal = [
        pair(BENCH, max - 1, max - 2),
        pair("NSE:PEER", max, max - 1),
    ]
    .concat();
    let report = compare(&almost_equal, &["NSE:PEER"]);
    assert!(report.rows[0].excess_return_pp.unwrap() > 0.);
    assert!(report.rows[0].relative_return_pct.unwrap() > 0.);
}

#[test]
fn reject_invalid_windows_names_and_ambiguous_histories_even_outside_the_period() {
    let peers = ["NSE:PEER".to_owned()];
    for (start, end) in [
        (THROUGH, FROM),
        (FROM, FROM),
        ("2025-01-1", THROUGH),
        (FROM, "2025-02-29"),
    ] {
        assert!(compare_period(&[], &peers, BENCH, start, end).is_err());
    }
    for names in [
        vec![],
        vec!["nse:reference".into()],
        vec!["NSE:A".into(), " nse:a ".into()],
        vec!["bad".into()],
    ] {
        assert!(compare_period(&[], &names, BENCH, FROM, THROUGH).is_err());
    }
    assert!(compare_period(&[], &peers, "BAD", FROM, THROUGH).is_err());
    let mut names: Vec<_> = (0..256).map(|n| format!("NSE:S{n}")).collect();
    assert_eq!(
        compare_period(&[], &names, BENCH, FROM, THROUGH)
            .unwrap()
            .rows
            .len(),
        256
    );
    names.push("NSE:ONE_MORE".into());
    assert!(compare_period(&[], &names, BENCH, FROM, THROUGH).is_err());
    for date in [FROM, THROUGH, "2026-01-01"] {
        let b = bar("NSE:PEER", date, 100);
        let duplicate = [b.clone(), b];
        assert!(compare_period(&duplicate, &peers, BENCH, FROM, THROUGH).is_err());
        let bad = [bar("NSE:UNSELECTED", date, 0)];
        assert!(compare_period(&bad, &peers, BENCH, FROM, THROUGH).is_err());
    }
}
