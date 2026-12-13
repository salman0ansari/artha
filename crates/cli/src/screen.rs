//! A screen recipe contains filters only. The data source and cutoff belong
//! to each invocation, never to the file.
use crate::{Output, local::read_bounded, open_workspace, workspace};
use anyhow::{Result, anyhow, bail, ensure};
use artha_analytics::{ScreenFilter, ScreenQuery, screen_query};
use artha_data::Database;
use artha_domain::format_inr;
use clap::Args;
use serde::{Deserialize, Deserializer, Serialize};
use std::{
    fs,
    io::{ErrorKind, Write},
    path::{Component, Path, PathBuf},
};
use tempfile::NamedTempFile;

const VERSION: u8 = 1;
const MAX_BYTES: usize = 4096;

#[derive(Args)]
pub struct ScreenArgs {
    /// Use stored bars through this trading date, inclusive. Not a historical membership list.
    #[arg(long, value_name = "YYYY-MM-DD")]
    as_of: Option<String>,
    /// Use current local watchlist members, not historical membership at the cutoff.
    #[arg(long, value_name = "NAME", conflicts_with = "save_recipe")]
    watchlist: Option<String>,
    /// Run a local .json screen instead of supplying filter flags.
    #[arg(long, value_name = "PATH", conflicts_with_all = ["filters", "save_recipe"])]
    recipe: Option<PathBuf>,
    /// Save filters to a new .json file without opening a workspace or running the screen.
    #[arg(long, value_name = "PATH", conflicts_with = "as_of")]
    save_recipe: Option<PathBuf>,
    #[command(flatten)]
    filters: Recipe,
}

// An omitted bound is fine. An explicit null is not a bound.
fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Args, Deserialize, Serialize)]
#[group(id = "filters", multiple = true)]
#[serde(deny_unknown_fields)]
struct Recipe {
    #[arg(skip = VERSION)]
    version: u8,
    /// AND conditions, e.g. "close > sma20 AND rsi14 <= 65".
    #[arg(long)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    query: Option<String>,
    #[arg(long)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_volume: Option<u64>,
    #[arg(long, allow_negative_numbers = true)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_return_pct: Option<f64>,
    #[arg(long, allow_negative_numbers = true)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    max_return_pct: Option<f64>,
    #[arg(long)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    min_rsi: Option<f64>,
    #[arg(long)]
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    max_rsi: Option<f64>,
    #[arg(long)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    above_sma_20: bool,
}

fn local_json(path: &Path) -> Result<()> {
    // Exclude URI schemes, network paths and alternate data streams.
    let bytes = path.as_os_str().as_encoded_bytes();
    ensure!(
        path.extension().is_some_and(|ext| ext == "json")
            && !bytes.starts_with(b"//")
            && !bytes.starts_with(b"\\\\")
            && !path.components().any(
                |part| matches!(part, Component::Normal(s) if s.as_encoded_bytes().contains(&b':'))
            ),
        "expected a local .json file"
    );
    Ok(())
}

impl Recipe {
    fn compile(&self, saved: bool) -> Result<(ScreenFilter, ScreenQuery)> {
        ensure!(self.version == VERSION, "unsupported screen recipe version");
        let filter = ScreenFilter {
            min_volume: self.min_volume,
            min_return_pct: self.min_return_pct,
            max_return_pct: self.max_return_pct,
            min_rsi: self.min_rsi,
            max_rsi: self.max_rsi,
            above_sma_20: self.above_sma_20,
        };
        let query = self
            .query
            .as_deref()
            .map(ScreenQuery::parse)
            .transpose()?
            .unwrap_or_default();
        filter.validate()?;
        if saved {
            ensure!(
                self.query.is_some()
                    || self.min_volume.is_some()
                    || self.min_return_pct.is_some()
                    || self.max_return_pct.is_some()
                    || self.min_rsi.is_some()
                    || self.max_rsi.is_some()
                    || self.above_sma_20,
                "a screen recipe needs at least one filter"
            );
        }
        Ok((filter, query))
    }

    fn read(path: &Path) -> Result<Self> {
        local_json(path)?;
        let raw = read_bounded(path, MAX_BYTES).map_err(|_| {
            anyhow!("expected a regular screen recipe of at most {MAX_BYTES} bytes")
        })?;
        // Serde also accepts a positional array for a struct; require named
        // fields. Decode directly so duplicate keys cannot get collapsed.
        ensure!(
            raw.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'{'),
            "expected a screen recipe JSON object"
        );
        serde_json::from_slice(&raw).map_err(|e| {
            anyhow!(
                "invalid screen recipe JSON at line {}, column {}",
                e.line(),
                e.column()
            )
        })
    }

    fn save_new(&self, path: &Path) -> Result<()> {
        local_json(path)?;
        let mut raw = serde_json::to_vec_pretty(self)?;
        raw.push(b'\n');
        ensure!(
            raw.len() <= MAX_BYTES,
            "screen recipe exceeds {MAX_BYTES} bytes"
        );
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        ensure!(
            fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir()),
            "expected an existing recipe directory"
        );
        // Like Markdown export, publish only a complete file. The final
        // no-clobber operation arbitrates concurrent saves and symlinks.
        let mut temp =
            NamedTempFile::new_in(dir).map_err(|_| anyhow!("cannot prepare screen recipe"))?;
        temp.write_all(&raw)
            .and_then(|()| temp.as_file().sync_all())
            .map_err(|_| anyhow!("cannot write screen recipe"))?;
        match temp.persist_noclobber(path) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                bail!("screen recipe destination already exists")
            }
            Err(_) => bail!("cannot save screen recipe"),
        }
    }
}

pub fn run(args: ScreenArgs, path: Option<PathBuf>, output: &Output) -> Result<()> {
    ensure!(
        !output.demo || args.watchlist.is_none(),
        "watchlist screens require a local workspace, not --demo"
    );
    let recipe = match &args.recipe {
        Some(file) => Recipe::read(file)?,
        None => args.filters,
    };
    let (filter, query) = recipe.compile(args.recipe.is_some() || args.save_recipe.is_some())?;
    if let Some(file) = &args.save_recipe {
        recipe.save_new(file)?;
        return output.show(
            serde_json::json!({"saved": true, "version": VERSION}),
            |o| writeln!(o, "Saved screen filters only. No screen was run."),
        );
    }
    if let Some(date) = &args.as_of {
        artha_domain::validate_date(date)?;
    }
    let read_only = args.as_of.is_some() || args.recipe.is_some() || args.watchlist.is_some();
    let db = if !output.demo && read_only {
        Database::open_read_only(workspace(path)?)?
    } else {
        open_workspace(path, output.demo)?
    };
    let mut rows = Vec::new();
    db.for_each_scoped_history(
        args.as_of.as_deref(),
        args.watchlist.as_deref(),
        |history| {
            rows.extend(screen_query(history, &filter, &query)?);
            Ok(())
        },
    )?;
    output.show(&rows, |o| {
        if let Some(name) = &args.watchlist {
            writeln!(
                o,
                "Watchlist: {} · current local membership, not historical",
                name.trim()
            )?;
        }
        if let Some(date) = &args.as_of {
            writeln!(o, "Stored trading dates through {date} · research only")?;
        }
        if rows.is_empty() {
            writeln!(o, "No local instruments match.")?;
        }
        for row in &rows {
            writeln!(
                o,
                "{}  {}  close {} INR  volume {}",
                row.instrument,
                row.latest.date,
                format_inr(row.latest.close_paise),
                row.volume
            )?;
        }
        Ok(())
    })
}
