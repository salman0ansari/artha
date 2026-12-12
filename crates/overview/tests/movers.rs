//! Invented observations, using the same synthetic sector file as the demo.
use anyhow::Result;
use artha_domain::Bar;
use artha_overview::{Mover, SessionStatus, movers};

const MAP: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/sectors.csv");
const NOW: &str = "2025-05-09";
const PRIOR: &str = "2025-05-07";
const A: &str = "NSE:ALPHA";
const B: &str = "NSE:BETA";
const C: &str = "NSE:GAMMA";
const D: &str = "BSE:900001";

fn bar(symbol: &str, date: &str, price: i64, volume: u64) -> Bar {
    Bar {
        instrument: symbol.into(),
        date: date.into(),
        open_paise: price,
        high_paise: price,
        low_paise: price,
        close_paise: price,
        volume,
    }
}

fn sessions(values: [(&str, i64, i64, u64); 4]) -> Vec<Bar> {
    values
        .into_iter()
        .flat_map(|(key, previous, current, volume)| {
            [
                bar(key, PRIOR, previous, 999_999),
                bar(key, NOW, current, volume),
            ]
        })
        .collect()
}

fn ranked(rows: &[Mover]) -> Vec<(&str, usize)> {
    rows.iter()
        .map(|r| (r.instrument.as_str(), r.rank))
        .collect()
}

#[test]
fn lists_rank_percent_not_paise_or_turnover_and_heat_uses_all_members() -> Result<()> {
    let mut prices = sessions([
        (A, 100, 110, 0),
        (B, 1000, 960, 1),
        (C, 2000, 2100, 2),
        (D, 100, 90, 1000),
    ]);
    let r = movers(&prices, MAP, NOW, 1)?;
    assert_eq!(r.previous_session.as_deref(), Some(PRIOR));
    assert_eq!(r.breadth.compared(), 4);
    assert_eq!(ranked(&r.gainers), [(A, 1)]);
    assert_eq!(ranked(&r.losers), [(D, 1)]);
    assert_eq!(ranked(&r.active), [(D, 1)]);
    assert_eq!(r.active[0].volume, 1000);
    assert_eq!(r.active[0].return_pct, -10.0);
    assert_eq!(r.heatmap[0].sector, "Example services");
    assert_eq!(r.heatmap[0].breadth.equal_weight_return_pct, Some(-7.0));
    assert_eq!(r.heatmap[1].breadth.equal_weight_return_pct, Some(7.5));
    prices.reverse();
    assert_eq!(r, movers(&prices, MAP, NOW, 1)?);
    let full = movers(&prices, MAP, NOW, 100)?;
    assert_eq!(full.heatmap, r.heatmap);
    assert_eq!(ranked(&full.active), [(D, 1), (C, 2), (B, 3)]);
    Ok(())
}

#[test]
fn list_ranks_restart_and_ties_have_a_stable_hard_cutoff() -> Result<()> {
    let prices = sessions([
        (A, 100, 90, 99),
        (D, 200, 180, 99),
        (B, 100, 99, 35),
        (C, 100, 100, 85),
    ]);
    let r = movers(&prices, MAP, NOW, 10)?;
    assert!(r.gainers.is_empty());
    assert_eq!(ranked(&r.losers), [(D, 1), (A, 1), (B, 3)]);
    assert_eq!(ranked(&r.active), [(D, 1), (A, 1), (C, 3), (B, 4)]);
    assert_eq!(r.breadth.unchanged, 1);
    let one = movers(&prices, MAP, NOW, 1)?;
    assert_eq!(ranked(&one.losers), [(D, 1)]);
    assert_eq!(ranked(&one.active), [(D, 1)]);
    Ok(())
}

#[test]
fn exact_keys_survive_floating_point_collisions_in_both_directions() -> Result<()> {
    let n = i64::MAX;
    let prices = sessions([
        (A, 1, n - 1, n as u64 - 1),
        (B, 1, n, n as u64),
        (C, n, 1, 2),
        (D, n - 1, 1, 1),
    ]);
    let r = movers(&prices, MAP, NOW, 10)?;
    assert_eq!(r.gainers[0].return_pct, r.gainers[1].return_pct);
    assert_eq!(r.losers[0].return_pct, r.losers[1].return_pct);
    assert_eq!(ranked(&r.gainers), [(B, 1), (A, 2)]);
    assert_eq!(ranked(&r.losers), [(C, 1), (D, 2)]);
    assert_eq!(ranked(&r.active), [(B, 1), (A, 2), (C, 3), (D, 4)]);
    Ok(())
}

#[test]
fn no_carry_forward_cross_date_activity_or_hidden_unavailable_cells() -> Result<()> {
    let prices = [
        bar(A, PRIOR, 125, 300),
        bar(A, NOW, 125, 20),
        bar(A, "2025-05-12", 1, 99_999),
        bar(B, "2025-05-06", 10, 100),
        bar(B, NOW, 100, 95_000),
        bar(C, PRIOR, 90, 99_999),
        bar(D, "2025-05-12", 888, 2),
        bar("NSE:OTHER", "2025-05-08", 100, 900),
        bar("NSE:OTHER", NOW, 222, 90_000),
    ];
    let r = movers(&prices, MAP, NOW, 10)?;
    assert_eq!(r.previous_session.as_deref(), Some(PRIOR));
    assert_eq!(r.unmapped, ["NSE:OTHER"]);
    assert_eq!(r.breadth.compared(), 1);
    assert!(r.gainers.is_empty() && r.losers.is_empty());
    assert_eq!(ranked(&r.active), [(A, 1)]);
    assert_eq!(r.active[0].volume, 20);
    assert_eq!(r.unavailable.len(), 3);
    assert_eq!(r.unavailable[0].status, SessionStatus::Missing);
    assert_eq!(r.unavailable[1].status, SessionStatus::NoBaseline);
    assert_eq!(r.unavailable[2].status, SessionStatus::Stale);
    assert_eq!(r.unavailable[2].last_date.as_deref(), Some(PRIOR));
    assert_eq!(r.heatmap[0].breadth.equal_weight_return_pct, None);
    assert_eq!(r.heatmap[1].breadth.equal_weight_return_pct, Some(0.0));
    assert_eq!(r.heatmap[1].breadth.compared(), 1);
    assert_eq!(r.heatmap[1].breadth.total, 2);
    let json = serde_json::to_value(&r)?;
    assert!(json["heatmap"][0]["breadth"]["equal_weight_return_pct"].is_null());
    assert_eq!(json["unavailable"][1]["status"], "no_baseline");
    Ok(())
}

#[test]
fn no_common_session_does_not_fall_back_even_for_volume() -> Result<()> {
    for prices in [
        vec![],
        vec![bar(B, NOW, 100, 1)],
        vec![bar(C, PRIOR, 100, 1)],
    ] {
        let r = movers(&prices, MAP, NOW, 10)?;
        assert!(r.active.is_empty() && r.gainers.is_empty() && r.losers.is_empty());
        assert_eq!(r.unavailable.len(), 4);
        assert!(
            r.heatmap
                .iter()
                .all(|s| s.breadth.equal_weight_return_pct.is_none())
        );
    }
    Ok(())
}

#[test]
fn rejects_invalid_limits_and_ambiguous_or_invalid_bars() {
    for limit in [0, 101, usize::MAX] {
        assert!(movers(&[], MAP, NOW, limit).is_err());
    }
    let duplicates = [bar(A, NOW, 100, 10), bar(A, NOW, 100, 20)];
    assert!(movers(&duplicates, MAP, NOW, 5).is_err());
    assert!(movers(&[bar(B, NOW, 10, u64::MAX)], MAP, NOW, 5).is_err());
    assert!(movers(&[], MAP, "2025-02-29", 5).is_err());
}
