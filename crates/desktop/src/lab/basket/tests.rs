use super::*;
use artha_data::Database;
use artha_domain::Bar;
use std::sync::Arc;

fn evaluate(lab: &Lab, db: &Database) -> Result<Outcome> {
    Request::new(&lab.form, lab.basket.as_ref().unwrap())?.evaluate(db)
}

fn demo() -> Result<(Database, Lab)> {
    let db = Database::memory()?;
    db.load_demo()?;
    let lab = Lab::for_basket(&db.instruments()?, Some("NSE:ALPHA"), true);
    Ok((db, lab))
}

/// Deliberately small, whole-share affordable marks. Only set up the
/// requested private test database; no file, network or account needed.
fn inputs(count: usize, missing: Option<usize>) -> Result<(Database, Lab)> {
    let db = Database::memory()?;
    for i in 0..count {
        let bars = (1..=6)
            .filter(|&day| day != 2 || missing != Some(i))
            .map(|day| Bar {
                instrument: format!("NSE:S{i}"),
                date: format!("2025-01-{day:02}"),
                open_paise: 10_000,
                high_paise: 10_200,
                low_paise: 9_800,
                close_paise: 10_000 + day,
                volume: 1_000,
            })
            .collect::<Vec<_>>();
        db.import_bars(&bars, "test-only synthetic history")?;
    }
    let lab = Lab::for_basket(&db.instruments()?, Some("NSE:S0"), false);
    Ok((db, lab))
}

#[test]
fn ranked_decisions_match_the_eligible_open_and_end_positions() -> Result<()> {
    let (db, mut lab) = demo()?;
    let out = Arc::new(evaluate(&lab, &db)?);
    let r = &out.report;
    let details = r.basket.as_ref().unwrap();
    let first = &details.decisions[0];
    let marks = &r.result.equity;
    assert_eq!(r.unit.quote(), "INR");
    assert_eq!(r.unit.base(), "positions");
    assert_eq!(details.universe, db.instruments()?);
    assert_eq!(first.lookback_start.as_ref(), Some(&marks[0].date));
    assert_eq!(first.signal_date, marks[10].date);
    assert_eq!(first.ranking.iter().filter(|v| v.selected).count(), 2);
    let open = first.execution.as_ref().unwrap();
    assert_eq!(open.date, marks[11].date);
    assert_eq!(open.date, details.first_execution);
    assert_eq!(r.buy_and_hold.trades[0].date, open.date);
    assert!(r.result.trades.iter().all(
        |t| t.signal_date < t.date && details.universe.contains(t.instrument.as_ref().unwrap())
    ));
    assert!(r.result.fees > 0 && r.result.slippage > 0);
    assert_eq!(r.result.ending_quantity, details.positions.len() as u128);
    assert_eq!(
        r.result.ending_equity,
        marks.last().unwrap().cash
            + details
                .positions
                .iter()
                .map(|p| p.market_value_paise as u128)
                .sum::<u128>()
    );
    assert!(r.result.round_trips.is_none());
    assert!(details.decision_at(&marks[9].date).is_none());
    lab.finish(out.clone());
    assert!(lab.form.fields[0].value.is_empty());
    assert_eq!(lab.form.fields[1].value, r.first_date);
    lab.cursor = 0;
    lab.select_basket(Command::Decision(false))?;
    assert_eq!(lab.cursor, 10);
    lab.select_basket(Command::Decision(false))?;
    assert_eq!(lab.cursor, 20);
    lab.select_basket(Command::Decision(true))?;
    assert_eq!(lab.cursor, 10);
    Ok(())
}

#[test]
fn named_hold_never_changes_the_universe_or_static_benchmark() -> Result<()> {
    let (db, mut lab) = demo()?;
    for external in [false, true] {
        if external {
            lab.select_basket(Command::Compare(None))?;
            lab.select_basket(Command::Toggle(0))?;
        }
        let plain = evaluate(&lab, &db)?;
        lab.select_basket(Command::Compare(Some(0)))?;
        let compared = evaluate(&lab, &db)?;
        let a = &plain.report;
        let b = &compared.report;
        let named = b.named().unwrap();
        assert_eq!(a.result.ending_equity, b.result.ending_equity);
        assert_eq!(a.buy_and_hold.ending_equity, b.buy_and_hold.ending_equity);
        let details = b.basket.as_ref().unwrap();
        assert_eq!(a.basket.as_ref().unwrap().decisions, details.decisions);
        assert_eq!(details.universe.contains(&named.instrument), !external);
        assert_eq!(named.result.trades[0].date, details.first_execution);
        assert_eq!(named.result.equity.len(), b.bars);
        assert!(
            named.result.equity.iter().zip(&b.result.equity).all(
                |(a, b)| a.date == b.date && (compared.low..=compared.high).contains(&a.equity)
            )
        );
        assert!((b.result.return_pct - named.result.return_pct - named.excess_pp).abs() < 1e-9);
    }
    Ok(())
}

#[test]
fn research_only_history_is_withheld_before_bounds_for_members_and_benchmarks() -> Result<()> {
    let (db, mut lab) = inputs(3, None)?;
    lab.select_basket(Command::Toggle(1))?;
    lab.form.edit(1, true, Some("2025-01-02"))?;
    // Tag an observation before the selected date range.
    let restricted = db.simulation_history("NSE:S2")?;
    db.import_bars(&restricted[..1], "nse-udiff-local:restricted")?;
    assert_eq!(
        evaluate(&lab, &db)?.report.bars,
        5,
        "unselected histories are not loaded"
    );
    for cmd in [Command::Compare(Some(2)), Command::Toggle(2)] {
        lab.select_basket(cmd)?;
        let err = evaluate(&lab, &db)
            .err()
            .expect("must withhold tagged data");
        assert!(
            err.to_string().contains("not available for simulation"),
            "{err:#}"
        );
        lab.select_basket(Command::Compare(None))?;
    }
    Ok(())
}

#[test]
fn gaps_are_not_intersected_or_filled_for_members_or_benchmarks() -> Result<()> {
    let (db, mut lab) = inputs(3, Some(2))?;
    lab.select_basket(Command::Toggle(1))?;
    for cmd in [Command::Compare(Some(2)), Command::Toggle(2)] {
        lab.form.edit(1, true, None)?;
        lab.select_basket(cmd)?;
        let err = evaluate(&lab, &db)
            .err()
            .expect("cannot price missing stock");
        assert!(
            err.to_string().contains("missing NSE:S2 on 2025-01-02"),
            "{err:#}"
        );
        lab.form.edit(1, true, Some("2025-01-03"))?;
        let r = evaluate(&lab, &db)?.report;
        assert_eq!(r.bars, 4);
        assert_eq!(r.first_date, "2025-01-03");
        assert_eq!(r.basket.as_ref().unwrap().first_execution, "2025-01-04");
        lab.select_basket(Command::Compare(None))?;
    }
    Ok(())
}

#[test]
fn local_picker_is_explicit_and_filters_do_not_change_the_replay() -> Result<()> {
    let (db, mut lab) = inputs(3, None)?;
    assert!(lab.outcome.is_none());
    assert_eq!(lab.basket.as_ref().unwrap().members.len(), 1);
    assert!(evaluate(&lab, &db).is_err());
    assert!(lab.checked_experiment().is_err());
    lab.select_basket(Command::Toggle(1))?;
    lab.finish(Arc::new(evaluate(&lab, &db)?));
    lab.form.edit(0, true, Some("s2"))?;
    lab.refresh_filter();
    assert_eq!(lab.basket.as_ref().unwrap().visible, vec![2]);
    lab.select_basket(Command::Members)?;
    assert!(lab.basket.as_ref().unwrap().visible.is_empty());
    lab.select_basket(Command::Toggle(0))?;
    lab.select_basket(Command::Compare(Some(0)))?;
    assert!(lab.outcome.is_some());
    lab.select_basket(Command::Members)?;
    lab.select_basket(Command::Toggle(0))?;
    assert!(lab.outcome.is_none());
    assert_eq!(lab.basket.as_ref().unwrap().members.len(), 3);
    lab.select_basket(Command::Clear)?;
    assert!(lab.basket.as_ref().unwrap().members.is_empty());
    assert!(lab.form.fields[0].value.is_empty());
    Ok(())
}

#[test]
fn same_session_fills_and_large_universes_remain_pageable() -> Result<()> {
    let (db, mut lab) = inputs(9, None)?;
    for n in 1..9 {
        lab.select_basket(Command::Toggle(n))?;
    }
    let out = Arc::new(evaluate(&lab, &db)?);
    assert_eq!(out.fills, vec![1; 9]);
    lab.finish(out.clone());
    assert_eq!(lab.basket.as_ref().unwrap().row_count(&out, lab.cursor), 9);
    lab.select_basket(Command::Page(false))?;
    assert_eq!(lab.basket.as_ref().unwrap().page, 1);
    lab.select_basket(Command::Tape(Tape::Holdings))?;
    assert_eq!(lab.basket.as_ref().unwrap().page, 0);
    assert_eq!(lab.basket.as_ref().unwrap().row_count(&out, lab.cursor), 9);
    lab.select_basket(Command::Tape(Tape::Ledger))?;
    assert_eq!(lab.tape_range(&out), 3..9);
    lab.move_page(true);
    assert_eq!(lab.cursor, 1);
    assert_eq!(lab.tape_range(&out), 0..3);
    lab.move_page(false);
    assert_eq!(lab.cursor, 1);
    assert_eq!(lab.tape_range(&out), 3..9);
    Ok(())
}

#[test]
fn invalid_strategy_dates_capital_and_excess_names_fail_closed() -> Result<()> {
    let (db, mut lab) = demo()?;
    for (index, text) in [
        (EVERY, "0"),
        (TOP, "0"),
        (TOP, "4"),
        (LOOKBACK, "0"),
        (3, "0"),
        (4, "10001"),
        (1, "2025-02-29"),
    ] {
        let old = lab.form.fields[index].value.clone();
        lab.form.edit(index, true, Some(text))?;
        assert!(evaluate(&lab, &db).is_err(), "{index}: {text}");
        lab.form.fields[index].value = old;
    }
    lab.form.edit(1, true, Some("2025-05-01"))?;
    assert!(
        evaluate(&lab, &db).is_err(),
        "no warm-up before selected date"
    );
    lab.form.edit(2, true, Some("2025-04-30"))?;
    assert!(evaluate(&lab, &db).is_err(), "reversed bounds");
    let names = (0..=MAX_ASSETS)
        .map(|i| format!("NSE:S{i}"))
        .collect::<Vec<_>>();
    let mut local = Lab::for_basket(&names, None, false);
    for n in 0..MAX_ASSETS {
        local.select_basket(Command::Toggle(n))?;
    }
    assert!(local.select_basket(Command::Toggle(MAX_ASSETS)).is_err());
    local.select_basket(Command::Compare(Some(MAX_ASSETS)))?;
    let err = evaluate(&local, &db)
        .err()
        .expect("65 distinct names denied before a read");
    assert!(err.to_string().contains("Maximum 64"));
    Ok(())
}

#[test]
fn last_close_without_an_open_stays_pending_and_small_capital_never_fakes_a_fill() -> Result<()> {
    let (db, mut lab) = inputs(2, None)?;
    lab.select_basket(Command::Toggle(1))?;
    lab.form.edit(EVERY, true, Some("1"))?;
    lab.form.edit(3, true, Some("1.00"))?;
    let output = evaluate(&lab, &db)?;
    let r = &output.report;
    let details = r.basket.as_ref().unwrap();
    let last = details.decisions.last().unwrap();
    assert_eq!(last.signal_date, r.last_date);
    assert!(last.execution.is_none());
    assert!(details.positions.is_empty());
    assert_eq!(r.result.skipped_entries, 10);
    assert!(r.result.trades.is_empty() && r.buy_and_hold.trades.is_empty());
    assert_eq!(r.result.ending_equity, 100);
    assert_eq!(output.low, output.high);
    assert_eq!(lab.tape_range(&output), 0..0);
    Ok(())
}
