use crate::{Output, workspace};
use anyhow::{Result, ensure};
use artha_views::{ChartStyle, SavedView, Views};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum View {
    /// List chart presets in the selected local workspace.
    List,
    /// Show one chart preset by exact name.
    Show { name: String },
    /// Save a new preset. An existing name is never overwritten.
    Save(Chart),
    /// Replace an existing chart preset explicitly.
    Update(Chart),
    /// Delete a chart preset by exact name, without deleting prices or holdings.
    Delete { name: String },
}

#[derive(Args)]
pub struct Chart {
    name: String,
    instrument: String,
    #[arg(long, default_value_t = 60)]
    sessions: usize,
    #[arg(long, default_value = "candles")]
    style: ChartStyle,
}

impl Chart {
    fn into_saved(self) -> Result<SavedView> {
        SavedView::new(&self.name, &self.instrument, self.sessions, self.style)
    }
}

pub fn views(command: View, db: Option<PathBuf>, out: &Output) -> Result<()> {
    ensure!(
        !out.demo,
        "saved views are separate from the synthetic demo"
    );
    let path = workspace(db)?;
    let print = |view: &SavedView, o: &mut dyn std::io::Write| {
        writeln!(
            o,
            "{} · {} · {} sessions · {}",
            view.name, view.instrument, view.sessions, view.style
        )
    };
    match command {
        View::List => {
            let views = Views::existing_for(&path)?
                .map(|store| store.list())
                .transpose()?
                .unwrap_or_default();
            out.show(&views, |o| {
                if views.is_empty() {
                    writeln!(o, "No saved chart views.")?;
                }
                for view in &views {
                    print(view, o)?;
                }
                Ok(())
            })
        }
        View::Show { name } => {
            let row = Views::existing_for(&path)?
                .ok_or_else(|| anyhow::anyhow!("no saved chart views"))?
                .open(&name)?;
            out.show(&row, |o| print(&row, o))
        }
        View::Save(chart) => {
            let view = chart.into_saved()?;
            Views::open_for(&path)?.save(&view)?;
            out.show(&view, |o| print(&view, o))
        }
        View::Update(chart) => {
            let view = chart.into_saved()?;
            Views::existing_for(&path)?
                .ok_or_else(|| anyhow::anyhow!("no saved chart views"))?
                .update(&view)?;
            out.show(&view, |o| print(&view, o))
        }
        View::Delete { name } => {
            Views::existing_for(&path)?
                .ok_or_else(|| anyhow::anyhow!("no saved chart views"))?
                .delete(&name)?;
            out.show(true, |o| {
                writeln!(o, "Removed the view only. Market data was not changed.")
            })
        }
    }
}

pub(super) fn read_bounded(file: &Path, limit: usize) -> Result<Vec<u8>> {
    use std::io::Read;
    let inspected = std::fs::symlink_metadata(file)?;
    ensure!(
        inspected.is_file() && inspected.len() <= limit as u64,
        "expected a bounded regular file"
    );
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let file = options.open(file)?;
    let observed = file.metadata()?;
    ensure!(
        observed.is_file() && observed.len() <= limit as u64,
        "expected a bounded regular file"
    );
    let mut raw = Vec::new();
    file.take((limit as u64) + 1).read_to_end(&mut raw)?;
    ensure!(raw.len() <= limit, "file exceeds the size bound");
    Ok(raw)
}

#[cfg(feature = "local-notes")]
pub fn summarize(file: PathBuf, model: &str, port: Option<u16>, out: &Output) -> Result<()> {
    ensure!(
        !out.demo,
        "choose an already exported, labeled Markdown report"
    );
    let raw = read_bounded(&file, artha_local_notes::MAX_REPORT_BYTES)?;
    let report = String::from_utf8(raw)?;
    let note = artha_local_notes::summarize(model, &report, port)?;
    out.show(&note, |o| writeln!(o, "{note}"))
}
