//! One explicitly selected data file, read once. Neither loading it nor
//! selecting another recipe queues a simulation. No path is interpreted
//! from the bundle: algorithm identity and values use the typed parser.
use super::{Command, Desk, Form, Job, Lab, Pane, model};
use anyhow::{Result, ensure};
use artha_analytics::strategies::{RecipeBundle, Strategy};
use gpui::{Context, KeyDownEvent, PathPromptOptions};
use std::{collections::BTreeMap, path::PathBuf};

pub enum Source {
    Example,
    Local(PathBuf),
}

impl Source {
    pub fn read(self, demo: bool) -> Result<RecipeBundle> {
        match (self, demo) {
            (Self::Example, true) => {
                RecipeBundle::parse(include_bytes!("../../fixtures/recipes.json"))
            }
            (Self::Local(path), false) => {
                ensure!(
                    path.is_absolute()
                        && path
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("json")),
                    "Choose an absolute path to one local .json file."
                );
                RecipeBundle::read(&path)
            }
            _ => anyhow::bail!("Local and synthetic recipe sources are separate."),
        }
    }
}

/// Keep only scalar summaries, not entire additional historical tapes.
pub struct Trial {
    pub net: f64,
    pub benchmark: f64,
    pub excess: f64,
    pub drawdown: f64,
    pub fills: usize,
    pub exposure: f64,
    pub fees: String,
}

pub struct Library {
    pub bundle: RecipeBundle,
    pub trials: BTreeMap<usize, Trial>,
    pub observed: String,
    window_tag: Option<u64>,
    prior_form: Form,
    prior_selected: usize,
}

impl Library {
    pub fn record(&mut self, selected: usize, outcome: &model::Outcome) {
        let report = &outcome.report;
        if self.window_tag != Some(outcome.window_tag) {
            self.trials.clear();
            self.window_tag = Some(outcome.window_tag);
            self.observed = format!(
                "{}   /   {} → {}   /   {} bars",
                report.instrument, report.first_date, report.last_date, report.bars
            );
        }
        self.trials.insert(
            selected,
            Trial {
                net: report.result.return_pct,
                benchmark: report.buy_and_hold.return_pct,
                excess: report.excess_return_pp,
                drawdown: report.result.max_drawdown_pct,
                fills: report.result.trades.len(),
                exposure: report.result.exposure_pct,
                fees: report.unit.cash(report.result.fees),
            },
        );
    }
}

impl Lab {
    pub fn invalidate_window(&mut self) {
        self.clear();
        if let Some(library) = &mut self.library {
            library.trials.clear();
            library.window_tag = None;
            library.observed.clear();
        }
    }

    pub fn install(&mut self, bundle: RecipeBundle) {
        if let Some(walk) = &mut self.forward {
            walk.grid = Some(bundle);
            self.editing = None;
            self.path = None;
            self.scroll.scroll_to_item(0);
            self.clear();
            return;
        }
        // Preserve all unsaved edits to the built-in model while reviewing.
        self.unload(false);
        let first = &bundle.strategies[0];
        let next = self.form.for_recipe(first);
        self.models = bundle.strategies.iter().map(|r| r.strategy).collect();
        self.library = Some(Library {
            bundle,
            trials: BTreeMap::new(),
            observed: String::new(),
            window_tag: None,
            prior_form: std::mem::replace(&mut self.form, next),
            prior_selected: self.selected,
        });
        self.selected = 0;
        self.editing = None;
        self.path = None;
        self.scroll.scroll_to_item(0);
        self.clear();
    }

    pub fn unload(&mut self, copy: bool) {
        let Some(library) = self.library.take() else {
            return;
        };
        self.models = Strategy::presets();
        if copy {
            self.selected = self
                .models
                .iter()
                .position(|s| s.name() == self.form.strategy.name())
                .unwrap_or(0);
        } else {
            self.selected = library.prior_selected;
            self.form = library.prior_form;
        }
        self.editing = None;
        self.path = None;
        self.scroll.scroll_to_item(0);
        self.clear();
    }

    pub fn choose(&mut self, index: usize) {
        let Some(&strategy) = self.models.get(index) else {
            return;
        };
        self.clear();
        self.selected = index;
        self.scroll.scroll_to_item(0);
        if let Some(library) = &self.library {
            self.form = self.form.for_recipe(&library.bundle.strategies[index]);
        } else {
            self.form.change_strategy(strategy);
        }
    }

    pub fn checked_experiment(&self) -> Result<model::Experiment> {
        ensure!(
            self.basket.is_none() && self.forward.is_none(),
            "Single-stock replay cannot run a basket or walk-forward grid."
        );
        let request = self.form.experiment()?;
        if let Some(library) = &self.library {
            let recipe = &library.bundle.strategies[self.selected];
            ensure!(
                request.strategy == recipe.strategy && request.config == recipe.config,
                "Recipe settings changed. Review the recipe again or use an editable copy."
            );
        }
        Ok(request)
    }

    pub fn edit_path(&mut self, input: Option<&str>) -> Result<()> {
        let Some(path) = &mut self.path else {
            return Ok(());
        };
        if self.replace {
            path.clear();
            self.replace = false;
        }
        if let Some(text) = input {
            if text.len() > 4096 - path.len() || text.chars().any(char::is_control) {
                path.clear();
                anyhow::bail!("Use one UTF-8 path of up to 4,096 bytes.");
            }
            path.push_str(text);
        } else {
            path.pop();
        }
        Ok(())
    }
}

impl Desk {
    pub fn read_recipes(&mut self, source: Source, cx: &mut Context<Self>) {
        if self.reject_non_stock_bundle(cx) {
            return;
        }
        if self.loading || self.picking {
            return;
        }
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        if let Source::Local(path) = &source
            && !self.view.demo
        {
            lab.path = Some(
                path.to_str()
                    .filter(|p| p.len() <= 4096 && !p.chars().any(char::is_control))
                    .unwrap_or("")
                    .to_owned(),
            );
            lab.replace = true;
        }
        lab.editing = None;
        if let Some(walk) = &mut lab.forward {
            // A failed replacement must not silently reuse an older grid.
            walk.grid = None;
        }
        lab.clear();
        let demo = self.view.demo;
        self.request(
            |tx| Job::Recipes(demo, source, tx),
            |pane, bundle| {
                if let Pane::Lab(lab) = pane {
                    lab.install(bundle);
                }
            },
            cx,
        );
        cx.notify();
    }

    fn reject_non_stock_bundle(&mut self, cx: &mut Context<Self>) -> bool {
        if matches!(&self.pane,Some(Pane::Lab(lab)) if lab.form.spot.is_some() || lab.basket.is_some())
        {
            self.error = Some(
                "JSON recipe bundles are for a single stock. Open the single-stock lab first."
                    .into(),
            );
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn open_recipes(&mut self, cx: &mut Context<Self>) {
        if self.reject_non_stock_bundle(cx) {
            return;
        }
        if self.view.demo && matches!(&self.pane, Some(Pane::Lab(lab)) if lab.forward.is_some()) {
            self.error =
                Some("Demo uses a fixed grid. Switch to local data to choose a JSON grid.".into());
            cx.notify();
        } else if self.view.demo {
            self.read_recipes(Source::Example, cx);
        } else if let Some(Pane::Lab(lab)) = &mut self.pane {
            lab.path = Some(String::new());
            lab.editing = None;
            lab.replace = true;
            self.error = None;
            cx.notify();
        }
    }

    pub(super) fn browse_recipes(&mut self, cx: &mut Context<Self>) {
        if self.view.demo || !matches!(&self.pane, Some(Pane::Lab(lab)) if lab.path.is_some()) {
            return;
        }
        self.picking = true;
        self.error = None;
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Preview strategy JSON".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = pick.await;
            let _ =
                this.update(cx, |this, cx| {
                    this.picking = false;
                    match paths {
                        Ok(Ok(Some(mut paths))) if paths.len() == 1 => {
                            this.read_recipes(Source::Local(paths.remove(0)), cx);
                        }
                        Ok(Ok(None)) => (),
                        _ => this.error = Some(
                            "Picker unavailable. Paste the absolute path or drop one JSON file."
                                .into(),
                        ),
                    }
                    cx.notify();
                });
        })
        .detach();
    }

    pub(super) fn recipe_path_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        let k = &e.keystroke;
        let cmd = k.modifiers.control || k.modifiers.platform;
        let input = match (cmd, k.key.as_str()) {
            (_, "enter") if !e.is_held => {
                self.lab_command(Command::PreviewPath, cx);
                return;
            }
            (true, "a") => {
                lab.replace = true;
                cx.notify();
                return;
            }
            (true, "v") => {
                let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) else {
                    return;
                };
                Some(text)
            }
            (false, "backspace" | "delete") => None,
            (false, key) => {
                let typed = k.key_char.as_deref().unwrap_or(key);
                if typed.chars().count() != 1 {
                    return;
                }
                Some(typed.to_string())
            }
            _ => return,
        };
        self.error = lab.edit_path(input.as_deref()).err().map(|e| e.to_string());
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artha_data::Database;
    use std::{fs, sync::Arc};
    use tempfile::tempdir;

    const JSON: &[u8] = include_bytes!("../../fixtures/recipes.json");

    #[test]
    fn local_input_is_a_single_bounded_json_file_never_a_demo_fallback() -> Result<()> {
        let dir = tempdir()?;
        let file = dir.path().join("input.JSON");
        fs::write(&file, JSON)?;
        assert!(Source::Example.read(false).is_err());
        assert!(Source::Local(file.clone()).read(true).is_err());
        assert!(
            Source::Local(PathBuf::from("input.JSON"))
                .read(false)
                .is_err()
        );
        let wrong = dir.path().join("prices.csv");
        fs::write(&wrong, JSON)?;
        assert!(Source::Local(wrong).read(false).is_err());
        let bundle = Source::Local(file.clone()).read(false)?;
        assert_eq!(bundle.id, "equity-replay");
        assert_eq!(fs::read(&file)?, JSON);
        fs::write(&file, br#"{"version":1,"id":"bad","name":"Bad bundle","strategies":[{"id":"script","label":"Invalid field","strategy":{"type":"buy_and_hold","executable":"not-allowed"}}]}"#)?;
        assert!(Source::Local(file.clone()).read(false).is_err());
        fs::write(&file, vec![b' '; 65_537])?;
        assert!(Source::Local(file).read(false).is_err());
        Ok(())
    }

    #[test]
    fn preview_and_selection_are_inert_and_locked_to_the_typed_definition() -> Result<()> {
        let mut lab = Lab::new("NSE:ALPHA");
        lab.form.edit(3, true, Some("12345.67"))?;
        lab.form.edit(2, true, Some("2025-04-30"))?;
        let original = lab.form.experiment()?;
        let bundle = Source::Example.read(true)?;
        lab.install(bundle.clone());
        for (index, recipe) in bundle.strategies.iter().enumerate() {
            lab.choose(index);
            assert!(lab.outcome.is_none());
            assert!(lab.library.as_ref().unwrap().trials.is_empty());
            let request = lab.checked_experiment()?;
            assert_eq!(request.strategy, recipe.strategy);
            assert_eq!(request.config, recipe.config);
            assert_eq!(request.through, original.through);
            assert_eq!(request.symbol, original.symbol);
        }
        // Even an accidental edit in some future input handler must not
        // mislabel a modified test with a recipe's name.
        lab.form.edit(5, true, Some("123"))?;
        assert!(lab.checked_experiment().is_err());
        lab.unload(false);
        let restored = lab.checked_experiment()?;
        assert_eq!(restored.config, original.config);
        assert_eq!(restored.strategy, original.strategy);
        assert!(lab.library.is_none() && lab.outcome.is_none());
        Ok(())
    }

    #[test]
    fn copies_detach_without_writing_or_reopening_the_bundle() -> Result<()> {
        let dir = tempdir()?;
        let file = dir.path().join("bundle.json");
        fs::write(&file, JSON)?;
        let mut lab = Lab::new("NSE:ALPHA");
        lab.install(Source::Local(file.clone()).read(false)?);
        let expected = lab.checked_experiment()?;
        fs::write(&file, b"not a recipe anymore")?;
        lab.choose(0);
        assert_eq!(lab.checked_experiment()?.config, expected.config);
        lab.unload(true);
        assert!(lab.library.is_none() && lab.outcome.is_none());
        assert_eq!(lab.models[lab.selected].name(), expected.strategy.name());
        assert_eq!(lab.checked_experiment()?.config, expected.config);
        lab.form.edit(5, true, Some("199"))?;
        assert_eq!(lab.checked_experiment()?.config.fee_bps, 199);
        assert_eq!(fs::read(&file)?, b"not a recipe anymore");
        Ok(())
    }

    #[test]
    fn comparison_only_keeps_individually_tested_recipes_on_identical_history() -> Result<()> {
        let db = Database::memory()?;
        db.load_demo()?;
        let mut lab = Lab::new("NSE:ALPHA");
        lab.install(Source::Example.read(true)?);
        for index in [0, 2] {
            lab.choose(index);
            let out = lab.checked_experiment()?.evaluate(&db)?;
            lab.finish(Arc::new(out));
        }
        lab.choose(1);
        assert!(lab.outcome.is_none());
        let library = lab.library.as_ref().unwrap();
        assert_eq!(
            library.trials.keys().copied().collect::<Vec<_>>(),
            vec![0, 2]
        );
        // Same dates, count and ticker, but one interior volume changed.
        let mut changed = db.simulation_history("NSE:ALPHA")?;
        changed[2].volume += 1;
        let other = Database::memory()?;
        other.import_bars(&changed, "permitted test history")?;
        let out = lab.checked_experiment()?.evaluate(&other)?;
        lab.finish(Arc::new(out));
        let library = lab.library.as_ref().unwrap();
        assert_eq!(library.trials.len(), 1);
        assert!(library.trials.contains_key(&1));
        lab.invalidate_window();
        assert!(lab.library.as_ref().unwrap().trials.is_empty());
        assert!(lab.outcome.is_none());
        Ok(())
    }

    #[test]
    fn invalid_path_paste_cannot_fall_back_to_a_previous_file() -> Result<()> {
        let mut lab = Lab::new("NSE:ALPHA");
        lab.path = Some("/tmp/old.json".into());
        lab.replace = true;
        assert!(lab.edit_path(Some("/tmp/one.json\n/tmp/two.json")).is_err());
        assert_eq!(lab.path.as_deref(), Some(""));
        assert!(lab.edit_path(Some(&"a".repeat(4097))).is_err());
        assert_eq!(lab.path.as_deref(), Some(""));
        lab.edit_path(Some("/tmp/new.json"))?;
        assert_eq!(lab.path.as_deref(), Some("/tmp/new.json"));
        Ok(())
    }
}
