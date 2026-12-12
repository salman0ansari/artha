//! Bounded declarative recipes shared by the CLI and desktop.
use super::{SimulationConfig, Strategy};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::Read,
    path::Path,
};

const VERSION: u32 = 1;
const MAX_BYTES: usize = 65_536;
const MAX_RECIPES: usize = 64;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeBundle {
    pub version: u32,
    pub id: String,
    pub name: String,
    pub strategies: Vec<Recipe>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    pub id: String,
    pub label: String,
    pub strategy: Strategy,
    #[serde(default)]
    pub config: SimulationConfig,
}

fn valid_id(id: &str) -> bool {
    (1..=48).contains(&id.len())
        && id.as_bytes()[0].is_ascii_lowercase()
        && id
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
        && !id.ends_with('-')
}

fn valid_label(label: &str) -> bool {
    !label.is_empty()
        && label.len() <= 100
        && label.trim() == label
        && !label.chars().any(char::is_control)
}

impl RecipeBundle {
    pub fn parse(raw: &[u8]) -> Result<Self> {
        ensure!(
            (1..=MAX_BYTES).contains(&raw.len()),
            "recipe bundle exceeds 64 KiB or is empty"
        );
        let bundle: Self =
            serde_json::from_slice(raw).context("invalid declarative strategy bundle")?;
        bundle.validate()?;
        Ok(bundle)
    }

    // Also needed for typed bundles built without the file decoder.
    pub(super) fn validate(&self) -> Result<()> {
        ensure!(
            self.version == VERSION,
            "unsupported strategy bundle version"
        );
        ensure!(
            valid_id(&self.id) && valid_label(&self.name),
            "invalid bundle name or ID"
        );
        ensure!(
            (1..=MAX_RECIPES).contains(&self.strategies.len()),
            "bundle needs 1 to {MAX_RECIPES} recipes"
        );
        let mut ids = HashSet::new();
        for entry in &self.strategies {
            ensure!(
                valid_id(&entry.id) && valid_label(&entry.label),
                "invalid recipe label or ID"
            );
            ensure!(ids.insert(&entry.id), "duplicate recipe ID");
            entry.strategy.minimum_bars()?;
            entry.config.validate()?;
        }
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self> {
        let meta = fs::symlink_metadata(path).context("locate local strategy bundle")?;
        ensure!(
            meta.is_file() && meta.len() <= MAX_BYTES as u64,
            "expected a regular strategy bundle at most 64 KiB"
        );
        let file = File::open(path).context("open local strategy bundle")?;
        let mut raw = Vec::new();
        file.take(MAX_BYTES as u64 + 1).read_to_end(&mut raw)?;
        Self::parse(&raw)
    }
}
