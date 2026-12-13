use super::*;
use crate::lab::Source;
use artha_analytics::Side;

const STOCK: &str = "BSE:900001";

fn sample() -> Result<Database> {
    let db = Database::memory()?;
    db.load_demo()?;
    Ok(db)
}

fn request(lab: &Lab) -> Result<Request> {
    lab.forward.as_ref().unwrap().request(&lab.form)
}

#[test]
fn each_selected_fold_uses_only_its_own_held_out_marks_and_training_ranks() -> Result<()> {
    let db = sample()?;
    let mut lab = Lab::for_forward(STOCK, true)?;
    let req = request(&lab)?;
    let bars = db.simulation_history(STOCK)?;
    let raw = evaluate(&bars, &req.grid, req.plan)?;
    let study = req.evaluate(&db)?;
    assert_eq!(study.folds.len(), 3);
    assert_eq!(study.summary, raw.summary);
    assert_eq!(study.summary.validation_bars, 45);
    assert!(study.tail.is_none());
    for (fold, original) in study.folds.iter().zip(&raw.folds) {
        assert_eq!(fold.training, original.training);
        assert_eq!(fold.validation, original.validation);
        assert_eq!(fold.scores, original.training_ranking);
        assert_eq!(fold.winner, original.selected_id);
        assert_eq!(fold.winner, fold.scores[0].recipe_id);
        let report = &fold.outcome.report;
        assert_eq!(report.initial, 1_000_000);
        assert_eq!(report.first_date, fold.validation.first_date);
        assert_eq!(report.last_date, fold.validation.last_date);
        assert_eq!(report.bars, 15);
        assert_eq!(report.buy_and_hold.trades[0].date, report.first_date);
        assert_eq!(
            report.buy_and_hold.trades[0].signal_date,
            fold.training.last_date
        );
        for (view, source) in [
            (&report.result, &original.validation_result),
            (&report.buy_and_hold, &original.buy_and_hold),
        ] {
            assert_eq!(view.ending_equity, source.ending_equity_paise as u128);
            assert_eq!(view.fees, source.fees_paise as u128);
            assert_eq!(view.slippage, source.slippage_paise as u128);
            assert_eq!(view.equity.len(), 15);
            for (mark, price) in view.equity.iter().zip(&source.equity) {
                assert_eq!(mark.date, price.date);
                assert_eq!(mark.equity, price.equity_paise as u128);
            }
        }
    }
    let first = study.folds[0].outcome.clone();
    let last = study.folds[2].outcome.clone();
    lab.install_study(study);
    assert!(Arc::ptr_eq(lab.outcome.as_ref().unwrap(), &last));
    assert_eq!(lab.form.fields[1].value, bars[0].date);
    assert_eq!(lab.form.fields[2].value, bars.last().unwrap().date);
    lab.hover = Some(5);
    lab.fill_index = Some(0);
    lab.select_fold(0);
    assert!(Arc::ptr_eq(lab.outcome.as_ref().unwrap(), &first));
    assert_eq!(lab.cursor, 14);
    assert!(lab.hover.is_none() && lab.fill_index.is_none());
    lab.invalidate_window();
    assert!(lab.outcome.is_none() && lab.forward.as_ref().unwrap().study.is_none());
    assert!(lab.forward.as_ref().unwrap().grid.is_some());
    Ok(())
}

#[test]
fn final_signal_stays_pending_even_with_a_later_unscored_open() -> Result<()> {
    let db = sample()?;
    let mut lab = Lab::for_forward(STOCK, true)?;
    for (i, text) in [(7, "44"), (8, "10"), (9, "10"), (2, "2025-04-04")] {
        lab.form.edit(i, true, Some(text))?;
    }
    let study = request(&lab)?.evaluate(&db)?;
    let tail = study.tail.as_ref().unwrap();
    assert_eq!(tail.first_date, "2025-04-04");
    assert_eq!(tail.bars, 1);
    let fold = &study.folds[1];
    assert_eq!(fold.winner, "ten");
    let ledger = &fold.outcome.report.result;
    assert_eq!(ledger.trades.len(), 1);
    let fill = &ledger.trades[0];
    assert_eq!(fill.signal_date, "2025-03-20");
    assert_eq!(fill.date, "2025-03-21");
    assert_eq!(fill.side, Side::Buy);
    assert_eq!(
        (fill.open, fill.fill, fill.quantity, fill.fee),
        (29_019, 29_034, 34, 988)
    );
    assert_eq!(ledger.slippage, 510);
    assert_eq!(ledger.ending_quantity, 34);
    assert_eq!(
        ledger.ending_equity,
        1_000_000 - 34 * 29_034 - 988 + 34 * 28_875
    );
    let trips = ledger.round_trips.as_ref().unwrap();
    assert_eq!(trips.closed, 0);
    assert_eq!(trips.pending, Some(Side::Sell));
    lab.install_study(study);
    assert_eq!(lab.outcome.as_ref().unwrap().report.last_date, "2025-04-03");
    assert_eq!(lab.form.fields[2].value, "2025-04-04");
    assert_eq!(lab.tape_range(lab.outcome.as_ref().unwrap()), 0..1);
    Ok(())
}

#[test]
fn uneven_steps_are_training_only_and_invalid_windows_do_not_fall_back() -> Result<()> {
    let db = sample()?;
    let mut lab = Lab::for_forward(STOCK, true)?;
    lab.form.edit(9, true, Some("18"))?;
    let study = request(&lab)?.evaluate(&db)?;
    assert_eq!(study.folds.len(), 2);
    assert_eq!(study.summary.validation_bars, 30);
    assert!(study.folds[0].gap.is_none());
    let gap = study.folds[1].gap.as_ref().unwrap();
    assert_eq!(gap.bars, 3);
    assert_eq!(gap.start_index, study.folds[0].validation.end_exclusive);
    assert_eq!(gap.end_exclusive, study.folds[1].validation.start_index);
    assert_eq!(study.tail.unwrap().bars, 12);
    lab.form.edit(9, true, Some("14"))?;
    assert!(
        request(&lab)
            .err()
            .unwrap()
            .to_string()
            .contains("overlapping")
    );
    lab.form.edit(9, true, None)?;
    assert!(request(&lab).is_err());
    lab.form.edit(9, true, Some("15"))?;
    lab.form.edit(7, true, Some("61"))?;
    assert!(request(&lab)?.evaluate(&db).is_err());
    lab.form.edit(2, true, Some("2025-02-30"))?;
    assert!(request(&lab).is_err());
    assert!(
        lab.forward
            .as_ref()
            .unwrap()
            .input_issue(&lab.form)
            .is_some()
    );
    lab.form.edit(2, true, Some("2025-04-03"))?;
    lab.form.edit(1, true, Some("2025-04-04"))?;
    assert!(request(&lab).is_err());
    lab.form.edit(1, true, Some("2020-01-01"))?;
    lab.form.edit(2, true, Some("2021-01-01"))?;
    assert!(
        request(&lab)?
            .evaluate(&db)
            .err()
            .unwrap()
            .to_string()
            .contains("No observed closes")
    );
    Ok(())
}

#[test]
fn local_json_is_an_inert_preview_and_cannot_replace_or_bypass_authorized_history() -> Result<()> {
    let mut lab = Lab::for_forward(STOCK, false)?;
    assert!(request(&lab).is_err());
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("fixed.json");
    std::fs::write(&file, GRID)?;
    assert!(Source::Local(file.clone()).read(true).is_err());
    lab.install(Source::Local(file.clone()).read(false)?);
    assert!(lab.library.is_none() && lab.outcome.is_none());
    assert!(lab.forward.as_ref().unwrap().study.is_none());
    assert!(lab.checked_experiment().is_err());
    assert!(lab.needs_explicit_run(false));
    std::fs::write(file, b"not JSON")?;
    let rows = sample()?.simulation_history(STOCK)?;
    let local = Database::memory()?;
    lab.form.edit(1, true, Some(&rows[1].date))?;
    let req = request(&lab)?;
    assert!(
        req.evaluate(&local)
            .err()
            .unwrap()
            .to_string()
            .contains("No local history")
    );
    local.import_bars(&rows[1..], "permitted fixture")?;
    let study = req.evaluate(&local)?;
    assert_eq!(study.history.bars, 89);
    assert_eq!(study.history.first_date, rows[1].date);
    local.import_bars(&rows[..1], "nse-udiff-local:restricted")?;
    let err = req.evaluate(&local).err().expect("restricted prefix");
    assert!(err.to_string().contains("not available for simulation"));
    lab.install_study(study);
    lab.install(Source::Example.read(true)?);
    assert!(lab.outcome.is_none() && lab.forward.as_ref().unwrap().study.is_none());
    assert!(
        request(&lab).is_err(),
        "mixed strategy bundle is not a grid"
    );
    Ok(())
}

#[test]
fn tab_skips_all_locked_fields_and_rank_pages_are_bounded() -> Result<()> {
    let mut lab = Lab::for_forward(STOCK, true)?;
    assert!(!lab.needs_explicit_run(true));
    let grid = lab.forward.as_mut().unwrap().grid.as_mut().unwrap();
    let first = grid.strategies[0].clone();
    grid.strategies = (2..14)
        .map(|period| {
            let mut row = first.clone();
            row.id = format!("p{period}");
            row.strategy = Strategy::Momentum {
                period,
                threshold_bps: 0,
            };
            row
        })
        .collect();
    let study = request(&lab)?.evaluate(&sample()?)?;
    assert_eq!(study.folds[0].scores.len(), 12);
    lab.install_study(study);
    lab.select_fold(0);
    let walk = lab.forward.as_mut().unwrap();
    let mut selected = None;
    for i in [0, 1, 2, 7, 8, 9, 0] {
        assert!(
            matches!(walk.key("tab", false, false, selected), Some(Command::Focus(j)) if j == i)
        );
        selected = Some(i);
    }
    assert!(matches!(
        walk.key("tab", false, true, selected),
        Some(Command::Focus(9))
    ));
    assert!(walk.key("d", false, false, selected).is_none());
    assert!(matches!(
        walk.key("down", false, false, None),
        Some(Command::Fold(1))
    ));
    assert!(matches!(
        walk.key("d", false, false, None),
        Some(Command::Ranks)
    ));
    for _ in 0..8 {
        walk.turn_page(false);
    }
    assert_eq!(walk.page, 2);
    for _ in 0..8 {
        walk.turn_page(true);
    }
    assert_eq!(walk.page, 0);
    Ok(())
}

#[test]
fn one_session_holdouts_have_one_mark_and_never_link_cash_between_folds() -> Result<()> {
    let mut lab = Lab::for_forward(STOCK, true)?;
    for i in [8, 9] {
        lab.form.edit(i, true, Some("1"))?;
    }
    let study = request(&lab)?.evaluate(&sample()?)?;
    assert_eq!(study.folds.len(), 45);
    assert_eq!(study.summary.validation_bars, 45);
    lab.install_study(study);
    for i in 0..45 {
        lab.select_fold(i);
        let out = lab.outcome.as_ref().unwrap();
        let r = &out.report;
        assert_eq!(r.initial, 1_000_000);
        assert_eq!(r.bars, 1);
        assert_eq!(r.first_date, r.last_date);
        assert_eq!(r.result.equity.len(), 1);
        assert_eq!(r.buy_and_hold.equity.len(), 1);
        assert_eq!(r.buy_and_hold.trades[0].date, r.first_date);
        assert_eq!(lab.cursor, 0);
        assert_eq!(out.path, vec![0]);
    }
    Ok(())
}

#[test]
fn gap_and_tail_keep_every_daily_mark_reachable_on_compact_pages() -> Result<()> {
    let mut lab = Lab::for_forward(STOCK, true)?;
    lab.form.edit(9, true, Some("18"))?;
    let study = request(&lab)?.evaluate(&sample()?)?;
    assert!(study.tail.is_some() && study.folds[1].gap.is_some());
    lab.install_study(study);
    lab.daily = true;
    let out = lab.outcome.as_ref().unwrap().clone();
    let mut seen = Vec::new();
    for expected in [11..15, 7..11, 3..7, 0..3] {
        let page = lab.tape_range(&out);
        assert_eq!(page, expected);
        assert!(page.contains(&lab.cursor));
        seen.extend(page);
        lab.move_page(true);
    }
    seen.sort_unstable();
    assert_eq!(seen, (0..15).collect::<Vec<_>>());
    for expected in [0..3, 3..7, 7..11, 11..15] {
        let page = lab.tape_range(&out);
        assert_eq!(page, expected);
        assert!(page.contains(&lab.cursor));
        lab.move_page(false);
    }
    assert_eq!(lab.cursor, out.report.bars - 1);
    assert_eq!(Lab::new(STOCK).tape_page_size(), super::super::PAGE);
    Ok(())
}
