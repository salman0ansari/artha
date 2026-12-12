//! A single SQLite owner off the window thread. Only one page and the selected
//! history cross the UI boundary for charts. Research uses one bounded result. Sample and local workspaces never share a DB.
use crate::research::{Panel, Query, Sheet};
use anyhow::{Result, ensure};
use artha_data::{DEMO_SOURCE, Database};
use artha_domain::Bar;
use futures_channel::oneshot;
use std::{
    collections::HashSet,
    fs::File,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, SyncSender},
    },
};

pub const PAGE: usize = 7;
const TREND: usize = 24;
pub const WATCH: &str = "Default";

#[derive(Default, Clone)]
pub struct View {
    pub demo: bool,
    pub watched: bool,
    pub query: String,
    pub index: usize,
}

pub enum Edit {
    Browse,
    Toggle(String, bool),
    Import(PathBuf),
}

#[derive(Default)]
pub struct Snapshot {
    pub page: Vec<Row>,
    pub at: usize,
    pub matched: usize,
    pub total: usize,
    pub watched: usize,
    pub bars: Arc<[Bar]>,
    pub indicators: Arc<[artha_analytics::Indicators]>,
    pub sources: Vec<String>,
    pub notice: Option<String>,
}

pub struct Row {
    pub symbol: String,
    pub watched: bool,
    pub close: Option<i64>,
    pub change: Option<f64>,
    pub trend: Vec<i64>,
}

impl Snapshot {
    pub fn selected(&self) -> Option<&Row> {
        self.page.get(self.at % PAGE)
    }
    pub fn provenance(&self) -> &'static str {
        match (
            self.sources.len(),
            self.sources.iter().any(|s| s == DEMO_SOURCE),
        ) {
            (0, _) => "NO SOURCE",
            (1, true) => "SYNTHETIC DEMO",
            (_, true) => "INCLUDES DEMO",
            _ => "IMPORTED",
        }
    }
}

type Response = Result<Snapshot>;
pub enum Job {
    Chart(View, Edit, oneshot::Sender<Response>),
    Research(Query, oneshot::Sender<Result<Sheet>>),
}

pub fn spawn(path: Option<PathBuf>) -> std::io::Result<SyncSender<Job>> {
    let (tx, rx) = mpsc::sync_channel::<Job>(1);
    std::thread::Builder::new()
        .name("artha-db".to_owned())
        .spawn(move || {
            let mut sample = None;
            let mut local = None;
            for job in rx {
                let demo = match job {
                    Job::Chart(ref view, ..) => view.demo,
                    Job::Research(query, reply) if query.panel != Panel::Breadth => {
                        let result = query.read(None);
                        let _ = reply.send(result);
                        continue;
                    }
                    Job::Research(ref query, _) => query.demo,
                };
                let slot = if demo { &mut sample } else { &mut local };
                let db = database(slot, demo, &path);
                match job {
                    Job::Chart(view, edit, reply) => {
                        let _ = reply.send(db.and_then(|db| read(db, &view, edit)));
                    }
                    Job::Research(query, reply) => {
                        let _ = reply.send(db.and_then(|db| query.read(Some(db))));
                    }
                }
            }
        })?;
    Ok(tx)
}

fn database<'a>(
    slot: &'a mut Option<Database>,
    demo: bool,
    path: &Option<PathBuf>,
) -> Result<&'a Database> {
    if slot.is_none() {
        *slot = Some(if demo {
            let db = Database::memory()?;
            db.load_demo()?;
            db
        } else {
            Database::open(match path {
                Some(p) => p.clone(),
                None => artha_data::default_path()?,
            })?
        });
    }
    Ok(slot.as_ref().expect("database was initialized"))
}

fn read(db: &Database, view: &View, edit: Edit) -> Response {
    let mut snapshot = Snapshot::default();
    match edit {
        Edit::Browse => {}
        Edit::Toggle(symbol, add) => {
            if add {
                db.watch_add(WATCH, &symbol)?;
            } else {
                db.watch_remove(WATCH, &symbol)?;
            }
        }
        Edit::Import(path) => {
            ensure!(
                !view.demo,
                "The demo is isolated. Switch to local data first."
            );
            ensure!(path.is_file(), "Choose a regular price CSV.");
            let report = db.import_csv(File::open(path)?)?;
            snapshot.notice = Some(format!(
                "{} added  ·  {} duplicates",
                report.inserted, report.duplicates
            ));
        }
    }
    let watch: HashSet<_> = db.watchlist(WATCH)?.into_iter().collect();
    snapshot.watched = watch.len();
    let mut names = db.instruments()?;
    snapshot.total = names.len();
    if view.watched {
        // A watchlist may contain symbols before their prices are imported.
        names = watch.iter().cloned().collect();
    }
    names.retain(|s| s.contains(&view.query));
    names.sort_by(|a, b| {
        b.starts_with("NSE:")
            .cmp(&a.starts_with("NSE:"))
            .then(a.cmp(b))
    });
    snapshot.matched = names.len();
    snapshot.at = view.index.min(names.len().saturating_sub(1));
    let start = snapshot.at / PAGE * PAGE;
    for (i, symbol) in names.into_iter().enumerate().skip(start).take(PAGE) {
        let bars = if snapshot.at == i {
            db.bars(&symbol)?
        } else {
            db.recent_bars(&symbol, TREND)?
        };
        let close = bars.last().map(|b| b.close_paise);
        let change = bars
            .last_chunk::<2>()
            .map(|[a, b]| (b.close_paise - a.close_paise) as f64 * 100. / a.close_paise as f64);
        let trend = bars[bars.len().saturating_sub(TREND)..]
            .iter()
            .map(|b| b.close_paise)
            .collect();
        if snapshot.at == i {
            snapshot.indicators = artha_analytics::indicators(&bars)?.into();
            snapshot.bars = bars.into();
            snapshot.sources = db.sources(&symbol)?;
        }
        snapshot.page.push(Row {
            watched: watch.contains(&symbol),
            symbol,
            close,
            change,
            trend,
        });
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_navigation_watchlist_and_source_are_isolated() {
        let dir = tempfile::tempdir().unwrap();
        let worker = spawn(Some(dir.path().join("workspace.db"))).unwrap();
        let request = |view: View, edit: Edit| {
            let (tx, mut rx) = oneshot::channel();
            worker.send(Job::Chart(view, edit, tx)).unwrap();
            for _ in 0..500 {
                if let Some(result) = rx.try_recv().unwrap() {
                    return result;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("database worker timeout")
        };
        let mut demo = View {
            demo: true,
            ..Default::default()
        };
        let all = request(demo.clone(), Edit::Browse).unwrap();
        assert_eq!(all.provenance(), "SYNTHETIC DEMO");
        assert!(!all.bars.is_empty());
        demo.query = "BETA".into();
        let beta = request(demo.clone(), Edit::Browse).unwrap();
        assert_eq!(beta.selected().unwrap().symbol, "NSE:BETA");
        let add = !beta.selected().unwrap().watched;
        let toggled = request(demo.clone(), Edit::Toggle("NSE:BETA".into(), add)).unwrap();
        assert_eq!(toggled.selected().unwrap().watched, add);
        assert!(request(demo, Edit::Import(PathBuf::new())).is_err());
        let local = request(View::default(), Edit::Browse).unwrap();
        assert_eq!((local.total, local.watched), (0, 0));
    }
}
