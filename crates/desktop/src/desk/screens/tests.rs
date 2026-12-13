use super::*;
use artha_data::CSV_HEADER;
use futures_channel::oneshot;
use std::{fmt::Write as _, fs, time::Duration};

fn execute(state: &mut Screens, db: &Database) {
    let request = state.begin().expect("valid draft");
    let ticket = request.ticket.clone();
    assert!(state.busy());
    assert!(state.begin().is_none(), "only one run per screen");
    let result = request.run(db);
    state.finish(&ticket, result);
    assert!(!state.busy());
}

#[test]
fn inclusive_cutoff_filters_before_studies_and_preview() -> Result<()> {
    let db = Database::memory()?;
    db.load_demo()?;
    let mut state = Screens::new();
    state.date.change(Some("2025-01-30"), false, DATE_LEN);
    execute(&mut state, &db);
    let report = state.result.as_ref().unwrap();
    assert_eq!((report.scanned, report.matches), (4, 0));
    assert!(state.chosen().is_none());
    assert_eq!(state.focus, Focus::Query);
    assert!(state.query.selected);
    for date in ["2025-01-31", "2025-02-01"] {
        state.edit(Focus::Date);
        state.date.change(Some(date), false, DATE_LEN);
        execute(&mut state, &db);
        let report = state.result.as_ref().unwrap();
        assert_eq!((report.scanned, report.matches), (4, 2));
        assert_eq!(report.through, date);
        for (hit, (id, price)) in report
            .hits
            .iter()
            .zip([("BSE:900001", 28175), ("NSE:ALPHA", 18455)])
        {
            assert_eq!(hit.row.instrument, id);
            assert_eq!(hit.row.latest.date, "2025-01-31");
            assert_eq!(hit.row.latest.close_paise, price);
            let last = hit.plot.bars().last().unwrap();
            assert_eq!(last.date, hit.row.latest.date);
            assert_eq!(last.close_paise, price);
            assert_eq!(hit.plot.bars().len(), 20);
        }
    }
    state.edit(Focus::Date);
    state.date.change(None, false, DATE_LEN);
    execute(&mut state, &db);
    let report = state.result.as_ref().unwrap();
    assert_eq!(report.matches, 3);
    let latest = state.chosen().unwrap();
    assert_eq!(latest.row.latest.date, "2025-05-09");
    assert_eq!(latest.plot.bars().len(), 21);
    assert_eq!(latest.plot.start, 19); // +19 warmup for SMA20, not a whole history
    Ok(())
}

#[test]
fn watch_is_current_and_empty_or_missing_never_means_all() -> Result<()> {
    let db = Database::memory()?;
    let input = format!(
        "{CSV_HEADER}\n\
        NSE:PAST,2025-01-01,10,10,10,10,100,test\n\
        NSE:PAST,2025-04-09,50,50,50,50,200,test\n\
        NSE:OTHER,2025-01-04,3,3,3,3,0,test\n\
        NSE:FUTURE,2025-01-05,1,1,1,1,0,test\n"
    );
    db.import_csv(input.as_bytes())?;
    let mut state = Screens::new();
    state.example("volume >= 0");
    state.date.change(Some("2025-01-04"), false, DATE_LEN);
    execute(&mut state, &db);
    assert_eq!(state.result.as_ref().unwrap().matches, 2);
    state.watch = true;
    execute(&mut state, &db);
    assert!(state.problem().unwrap().contains("Default"));
    assert!(!state.current());
    assert!(state.chosen().is_none());
    assert_eq!(state.result.as_ref().unwrap().matches, 2);
    db.watch_add(WATCH, "NSE:PAST")?;
    db.watch_add(WATCH, "NSE:FUTURE")?;
    db.watch_add(WATCH, "NSE:ABSENT")?;
    execute(&mut state, &db);
    let r = state.result.as_ref().unwrap();
    assert_eq!((r.scanned, r.matches), (1, 1));
    let selected = state.chosen().unwrap();
    assert_eq!(selected.row.instrument, "NSE:PAST");
    assert_eq!(selected.row.latest.date, "2025-01-01");
    assert_eq!(selected.plot.bars().len(), 1);
    for id in ["NSE:PAST", "NSE:FUTURE", "NSE:ABSENT"] {
        db.watch_remove(WATCH, id)?;
    }
    execute(&mut state, &db);
    assert!(state.current());
    assert_eq!(state.result.as_ref().unwrap().scanned, 0);
    assert!(state.chosen().is_none());
    Ok(())
}

#[test]
fn no_dispatch_on_invalid_formula_date_or_partial_paste() {
    let mut state = Screens::new();
    for expression in EXAMPLES {
        state.example(expression);
        assert!(ScreenQuery::parse(&state.query.text).is_ok());
        assert!(!state.busy());
    }
    for invalid in [
        "",
        "close > 0 OR volume > 5",
        "rsi14 > 200",
        "sma20 < volume",
    ] {
        state.example(invalid);
        assert!(state.begin().is_none());
        assert!(state.problem().is_some());
        assert_eq!(state.focus, Focus::Query);
    }
    state.example("close >= 10.25 AND return5_pct > -5.25");
    let original = state.query.text.clone();
    for invalid in ["a\nb", "₹10", &"x".repeat(QUERY_LEN + 1)] {
        state.query.change(Some(invalid), false, QUERY_LEN);
        assert_eq!(state.query.text, original);
        assert!(state.begin().is_none());
    }
    state.example(&original);
    state.date.change(Some("2025-02-29"), false, DATE_LEN);
    assert!(state.begin().is_none());
    assert_eq!(state.focus, Focus::Date);
    state.date.change(Some("2024-02-29"), false, DATE_LEN);
    state.date.change(Some("!"), false, DATE_LEN);
    assert!(state.begin().is_none());
    assert_eq!(state.date.text, "2024-02-29");
    state.date.change(Some("2024-02-29"), false, DATE_LEN);
    assert!(state.begin().is_some());
}

#[test]
fn editing_and_failed_reruns_disarm_previous_rows() -> Result<()> {
    let mut state = Screens::new();
    let db = Database::memory()?;
    db.load_demo()?;
    state.cycle(true);
    assert_eq!(state.focus, Focus::Date);
    state.cycle(false);
    assert_eq!(state.focus, Focus::Query);
    execute(&mut state, &db);
    assert_eq!(state.focus, Focus::Results);
    state.cycle(false);
    assert_eq!(state.focus, Focus::Query);
    state.cycle(true);
    assert_eq!(state.focus, Focus::Results);
    state.select(usize::MAX);
    assert_eq!(state.chosen().unwrap().row.instrument, "NSE:GAMMA");
    let rerun = state.begin().unwrap();
    assert!(state.chosen().is_none());
    state.finish(&rerun.ticket, Err(anyhow::anyhow!("fixture error")));
    assert!(state.problem().unwrap().contains("fixture error"));
    assert!(state.chosen().is_none());
    state.example(EXAMPLES[0]);
    state.select(0);
    assert!(state.chosen().is_none());
    assert_eq!(state.at, 2);
    execute(&mut state, &db);
    assert_eq!(state.at, 0);
    assert!(state.chosen().is_some());
    Ok(())
}

#[test]
fn closing_cancels_and_reopening_rejects_late_completions() -> Result<()> {
    let db = Database::memory()?;
    db.load_demo()?;
    let mut old = Screens::new();
    let request = old.begin().unwrap();
    let cancelled = request.ticket.clone();
    drop(old);
    assert!(request.run(&db).is_err());
    let mut new = Screens::new();
    let request = new.begin().unwrap();
    let fresh = request.ticket.clone();
    new.finish(&cancelled, Ok(Report::default()));
    assert!(new.busy() && new.result.is_none());
    new.finish(&fresh, request.run(&db));
    new.finish(&cancelled, Err(anyhow::anyhow!("old error")));
    assert!(new.current());
    assert!(new.problem().is_none());
    Ok(())
}

#[test]
fn compact_paging_caps_retained_previews_not_match_counts() -> Result<()> {
    let mut input = format!("{CSV_HEADER}\n");
    for i in 0..LIMIT + 7 {
        writeln!(input, "NSE:T{i:04},2025-01-02,10,10,10,10,100,test")?;
    }
    let db = Database::memory()?;
    db.import_csv(input.as_bytes())?;
    let mut state = Screens::new();
    state.example("volume = 100");
    execute(&mut state, &db);
    let report = state.result.as_ref().unwrap();
    assert_eq!(
        (report.scanned, report.matches, report.hits.len()),
        (LIMIT + 7, LIMIT + 7, LIMIT)
    );
    assert_eq!(page_size(620.), 6);
    assert_eq!(page_size(754.), 10);
    state.select(page_size(620.));
    assert_eq!(state.chosen().unwrap().row.instrument, "NSE:T0006");
    state.select(usize::MAX);
    assert_eq!(state.chosen().unwrap().row.instrument, "NSE:T0999");
    Ok(())
}

#[test]
fn existing_worker_separates_demo_and_read_only_local_scopes() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("screen.db");
    let worker = crate::store::spawn(Some(path.clone()))?;
    let run = |demo| -> Result<Report> {
        let mut s = Screens::new();
        let (tx, mut rx) = oneshot::channel();
        worker
            .send(Job::Screen(demo, s.begin().unwrap(), tx))
            .unwrap();
        for _ in 0..500 {
            if let Some(result) = rx.try_recv()? {
                return result;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        anyhow::bail!("worker timeout")
    };
    assert!(run(false).is_err());
    assert_eq!(run(true)?.matches, 3);
    assert!(!path.exists());
    Database::open(&path)?
        .import_csv(format!("{CSV_HEADER}\nNSE:LOCAL,2025-01-10,1,1,1,1,0,test\n").as_bytes())?;
    let before = fs::read(&path)?;
    let r = run(false)?;
    assert_eq!((r.scanned, r.matches), (1, 0));
    assert_eq!(run(true)?.scanned, 4);
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
