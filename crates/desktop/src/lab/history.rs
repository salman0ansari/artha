//! An explicit, read-only check for a single stock recipe. Never reuse this
//! snapshot to authorize a replay; Evaluate still gates the full instrument.
use super::{Desk, Experiment, Job, Lab, Pane};
use anyhow::Result;
use artha_data::{ReplayCoverage, ReplayInput};
use gpui::Context;

#[derive(Debug, Eq, PartialEq)]
pub enum HistoryStatus {
    Enough,
    Partial,
    Short,
    ResearchOnly,
}

pub struct History {
    request: Experiment,
    pub status: HistoryStatus,
    pub headline: String,
    pub detail: String,
}

impl Experiment {
    pub fn inspect(self, input: ReplayInput<'_>) -> Result<History> {
        let minimum = self.strategy.minimum_bars()?;
        let coverage = input.coverage(
            &self.symbol,
            self.from.as_deref(),
            self.through.as_deref(),
            minimum,
        )?;
        let (status, headline, detail) = explain(&coverage, minimum);
        Ok(History {
            request: self,
            status,
            headline,
            detail,
        })
    }
}

fn explain(report: &ReplayCoverage, minimum: usize) -> (HistoryStatus, String, String) {
    use HistoryStatus::*;
    if report.research_only {
        return (
            ResearchOnly,
            "Research only   /   0 bars eligible for replay".into(),
            "An NSE website tag blocks this entire stock, even outside these dates. Use a separate workspace with authorized data.".into(),
        );
    }
    let selected = report.selected.rows;
    let count = format!("{selected} selected   /   {minimum} required");
    let (Some(first), Some(last)) = (&report.available.first_date, &report.available.last_date)
    else {
        return (
            Short,
            format!("No daily history for {}", report.instrument),
            format!(
                "Import at least {minimum} authorized daily bars on the Desk or choose another stock."
            ),
        );
    };
    if selected == 0 {
        return (
            Short,
            format!("No bars in this window   /   {minimum} required"),
            format!("Stored dates: {first} to {last}. Choose All dates or change the bounds."),
        );
    }
    let missing = minimum.saturating_sub(selected);
    if missing > 0 {
        let why = if missing == 1 {
            "Enough closes for a decision, but no following open in this window.".into()
        } else {
            format!(
                "Warm-up needs {} closes and a following open inside the window.",
                minimum - 1
            )
        };
        let fix = if report.available.rows >= minimum {
            format!("Widen the dates within {first} to {last}.")
        } else {
            "Import more authorized daily history on the Desk.".into()
        };
        let unit = if missing == 1 { "bar" } else { "bars" };
        return (
            Short,
            format!("Need {missing} more daily {unit}   /   {count}"),
            format!("{why} {fix}"),
        );
    }
    if report.starts_before_history || report.ends_after_history {
        let edge = match (report.starts_before_history, report.ends_after_history) {
            (true, true) => "Both dates extend beyond",
            (true, false) => "The start precedes",
            _ => "The end extends beyond",
        };
        return (
            Partial,
            format!("Enough bars for a partial range   /   {count}"),
            format!("{edge} stored history ({first} to {last}). Only observed bars count."),
        );
    }
    (
        Enough,
        format!("Enough daily history   /   {count}"),
        format!(
            "Earliest possible decision: {} close, followed by the {} open.",
            report
                .first_possible_decision_date
                .as_deref()
                .unwrap_or("—"),
            report.first_possible_open_date.as_deref().unwrap_or("—"),
        ),
    )
}

impl Lab {
    pub fn recipe_history(&self) -> Option<&History> {
        // The normal selection/edit lifecycle clears the snapshot in clear().
        // Also reject any direct change to a locked setting or date.
        let history = self.history.as_ref()?;
        self.library.as_ref()?;
        (self.checked_experiment().ok()? == history.request).then_some(history)
    }
}

impl Desk {
    pub(super) fn check_recipe_history(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        if lab.library.is_none() || lab.path.is_some() || lab.outcome.is_some() {
            return;
        }
        // Do not clear individually tested trials, even if this read fails.
        lab.history = None;
        let request = match lab.checked_experiment() {
            Ok(request) => request,
            Err(error) => {
                self.error = Some(format!("{error:#}"));
                return;
            }
        };
        let demo = self.view.demo;
        self.request(
            |tx| Job::CheckHistory(demo, Box::new(request), tx),
            |pane, history| {
                if let Pane::Lab(lab) = pane {
                    lab.history = Some(history);
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lab::{
        Source,
        model::{FROM, THROUGH},
    };
    use artha_data::{Database, NSE_UDIFF_RESEARCH_PREFIX};
    use artha_domain::Bar;
    use futures_channel::oneshot;
    use std::{fs, sync::Arc};

    fn example() -> Result<Lab> {
        let mut lab = Lab::new("NSE:ALPHA");
        lab.install(Source::Example.read(true)?);
        Ok(lab)
    }

    #[test]
    fn selected_macd_needs_a_close_and_the_following_open_in_the_window() -> Result<()> {
        let mut lab = example()?;
        let db = Database::memory()?;
        db.load_demo()?;
        for (through, deficit) in [("2025-01-15", 27), ("2025-02-20", 1), ("2025-02-21", 0)] {
            lab.form.edit(THROUGH, true, Some(through))?;
            let check = lab.checked_experiment()?.inspect(ReplayInput::Demo)?;
            assert!(
                check
                    .headline
                    .contains(&format!("{} selected   /   35 required", 35 - deficit))
            );
            if deficit == 0 {
                assert_eq!(check.status, HistoryStatus::Enough);
                assert!(check.detail.contains("2025-02-20") && check.detail.contains("2025-02-21"));
            } else {
                assert_eq!(check.status, HistoryStatus::Short);
                assert!(check.headline.contains(&format!("Need {deficit} more")));
                assert_eq!(check.detail.contains("no following open"), deficit == 1);
            }
            assert_eq!(
                lab.checked_experiment()?.evaluate(&db).is_ok(),
                deficit == 0
            );
        }
        lab.form.edit(FROM, true, Some("2025-02-20"))?;
        let short = lab.checked_experiment()?.inspect(ReplayInput::Demo)?;
        assert!(short.headline.contains("Need 33 more"));
        assert!(lab.outcome.is_none() && lab.library.as_ref().unwrap().trials.is_empty());
        Ok(())
    }

    #[test]
    fn weekend_edges_partial_windows_and_absent_symbols_are_not_conflated() -> Result<()> {
        let mut lab = example()?;
        let mut inspect = |symbol: &str, from: &str, through: &str| -> Result<History> {
            for (i, value) in [symbol, from, through].into_iter().enumerate() {
                lab.form.edit(i, true, Some(value))?;
            }
            lab.checked_experiment()?.inspect(ReplayInput::Demo)
        };
        let weekend = inspect("NSE:ALPHA", "2025-01-04", "2025-05-11")?;
        assert_eq!(weekend.status, HistoryStatus::Enough);
        let partial = inspect("NSE:ALPHA", "2025-01-03", "2025-05-12")?;
        assert_eq!(partial.status, HistoryStatus::Partial);
        assert!(partial.detail.contains("2025-01-06 to 2025-05-09"));
        let empty = inspect("NSE:ALPHA", "2025-01-11", "2025-01-12")?;
        assert!(empty.headline.contains("No bars in this window"));
        let missing = inspect("NSE:ABSENT", "2025-01-01", "2025-05-09")?;
        assert!(missing.headline.contains("No daily history"));
        assert!(inspect("NSE:ALPHA", "2025-02-30", "2025-05-09").is_err());
        assert!(inspect("NSE:ALPHA", "2025-05-09", "2025-01-01").is_err());
        Ok(())
    }

    #[test]
    fn selection_and_edits_expire_checks_without_running_or_rewriting_trials() -> Result<()> {
        let mut lab = example()?;
        let db = Database::memory()?;
        db.load_demo()?;
        lab.finish(Arc::new(lab.checked_experiment()?.evaluate(&db)?));
        lab.clear();
        lab.history = Some(lab.checked_experiment()?.inspect(ReplayInput::Demo)?);
        assert!(lab.recipe_history().is_some());
        lab.choose(1);
        assert!(lab.recipe_history().is_none());
        lab.history = Some(lab.checked_experiment()?.inspect(ReplayInput::Demo)?);
        assert!(
            lab.recipe_history()
                .unwrap()
                .headline
                .contains("14 required")
        );
        assert!(lab.outcome.is_none());
        assert_eq!(lab.library.as_ref().unwrap().trials.len(), 1);
        // Even a direct change bypassing normal input invalidation cannot display stale success.
        lab.form.edit(THROUGH, true, Some("2025-01-07"))?;
        assert!(lab.recipe_history().is_none());
        lab.history = Some(lab.checked_experiment()?.inspect(ReplayInput::Demo)?);
        lab.form.edit(5, true, Some("123"))?;
        assert!(lab.recipe_history().is_none() && lab.checked_experiment().is_err());
        lab.invalidate_window();
        assert!(lab.history.is_none());
        assert!(lab.library.as_ref().unwrap().trials.is_empty());
        Ok(())
    }

    #[test]
    fn worker_is_read_only_and_out_of_range_restriction_beats_enough_bars() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("workspace.db");
        let worker = crate::store::spawn(Some(path.clone()))?;
        let check = |demo, lab: &Lab| -> Result<History> {
            let (tx, mut rx) = oneshot::channel();
            worker
                .send(Job::CheckHistory(
                    demo,
                    Box::new(lab.checked_experiment()?),
                    tx,
                ))
                .unwrap();
            for _ in 0..500 {
                if let Some(result) = rx.try_recv()? {
                    return result;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("worker timeout")
        };
        let mut lab = example()?;
        assert!(check(false, &lab).is_err());
        assert_eq!(check(true, &lab)?.status, HistoryStatus::Enough);
        assert!(!path.exists());
        lab.choose(4); // Buy and hold needs only two bars.
        lab.form.edit(FROM, true, Some("2025-01-06"))?;
        let bars = ["2025-01-03", "2025-01-06", "2025-01-11"].map(|date| Bar {
            instrument: "NSE:ALPHA".into(),
            date: date.into(),
            open_paise: 123456,
            high_paise: 123457,
            low_paise: 123455,
            close_paise: 123456,
            volume: 987654,
        });
        let db = Database::open(&path)?;
        db.import_bars(&bars, "private-fixture")?;
        let clean = check(false, &lab)?;
        assert_eq!(clean.status, HistoryStatus::Enough);
        assert!(clean.detail.contains("2025-01-11"));
        db.import_bars(
            &bars[..1],
            &format!("{NSE_UDIFF_RESEARCH_PREFIX}private-tag"),
        )?;
        assert!(lab.checked_experiment()?.evaluate(&db).is_err());
        drop(db);
        let before = fs::read(&path)?;
        let mtime = fs::metadata(&path)?.modified()?;
        let denied = check(false, &lab)?;
        assert_eq!(denied.status, HistoryStatus::ResearchOnly);
        assert!(denied.headline.contains("0 bars eligible"));
        let text = format!("{} {}", denied.headline, denied.detail);
        for token in ["private-", "123456", "987654", "2025-01-11", "more daily"] {
            assert!(!text.contains(token));
        }
        assert_eq!(fs::read(&path)?, before);
        assert_eq!(fs::metadata(&path)?.modified()?, mtime);
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
        Ok(())
    }
}
