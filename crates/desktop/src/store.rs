//! A single SQLite owner off the window thread. The launcher gets instrument
//! keys only. Charts get one selected history, one page of short close series,
//! an optional comparison and bounded filings / calendar excerpts.
//! Sample and local workspaces never share a DB or chart presets.
use crate::{
    evidence::{Observation, Preview, Summary},
    research::{Panel, Query, Sheet},
};
use anyhow::{Context, Result, ensure};
use artha_data::{DEMO_SOURCE, Database};
use artha_domain::Bar;
use artha_portfolio::Book;
use artha_views::{SavedView, Views};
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
    pub peer: Option<String>,
    pub links: Arc<crate::desk::Links>,
    pub company: Arc<crate::desk::company::Inputs>,
}

pub enum Edit {
    Browse,
    Toggle(String, bool),
    Import(PathBuf),
    Recall(SavedView),
    Locate(String, Option<String>),
}

#[derive(Default)]
pub struct Snapshot {
    pub page: Vec<Row>,
    pub inventory: Vec<String>,
    pub peer: Option<(String, Vec<crate::desk::Close>)>,
    pub brief: crate::desk::Brief,
    pub company: crate::desk::company::Company,
    pub at: usize,
    pub inspect: Option<usize>,
    pub matched: usize,
    pub total: usize,
    pub watched: usize,
    pub bars: Arc<[Bar]>,
    pub indicators: Arc<[artha_analytics::Indicators]>,
    pub sources: Vec<String>,
    pub notice: Option<String>,
    pub recalled: Option<SavedView>,
}

pub struct Row {
    pub symbol: String,
    pub watched: bool,
    pub close: Option<i64>,
    pub change: Option<f64>,
    pub trend: Vec<i64>,
    pub closes: Vec<crate::desk::Close>,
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
    Forward(
        bool,
        Box<crate::lab::forward::Request>,
        oneshot::Sender<Result<crate::lab::forward::Study>>,
    ),
    Basket(
        bool,
        Box<crate::lab::basket::Request>,
        oneshot::Sender<Result<Arc<crate::lab::Outcome>>>,
    ),
    SpotReplay(
        Box<crate::lab::SpotRequest>,
        oneshot::Sender<Result<Arc<crate::lab::Outcome>>>,
    ),
    Recipes(
        bool,
        crate::lab::Source,
        oneshot::Sender<Result<artha_analytics::strategies::RecipeBundle>>,
    ),
    CheckHistory(
        bool,
        Box<crate::lab::Experiment>,
        oneshot::Sender<Result<crate::lab::History>>,
    ),
    Evaluate(
        bool,
        Box<crate::lab::Experiment>,
        oneshot::Sender<Result<Arc<crate::lab::Outcome>>>,
    ),
    Summary(bool, Book, oneshot::Sender<Result<Option<Summary>>>),
    Preview(
        bool,
        Box<Observation>,
        oneshot::Sender<Result<Arc<Preview>>>,
    ),
    Export(Arc<Preview>, PathBuf, oneshot::Sender<Result<()>>),
    Chart(View, Edit, oneshot::Sender<Response>),
    Research(Query, oneshot::Sender<Result<Sheet>>),
    Screen(
        bool,
        crate::desk::screens::Request,
        oneshot::Sender<Result<crate::desk::screens::Report>>,
    ),
    ScreenLists(
        bool,
        std::sync::Weak<()>,
        oneshot::Sender<Result<Vec<String>>>,
    ),
    Presets(
        bool,
        Option<SavedView>,
        oneshot::Sender<Result<Vec<SavedView>>>,
    ),
}

pub fn spawn(path: Option<PathBuf>) -> std::io::Result<SyncSender<Job>> {
    let (tx, rx) = mpsc::sync_channel::<Job>(1);
    std::thread::Builder::new()
        .name("artha-db".to_owned())
        .spawn(move || {
            let mut sample = None;
            let mut local = None;
            let mut demo_views = None;
            for job in rx {
                match job {
                    Job::Forward(demo, request, reply) => {
                        let result =
                            database(if demo { &mut sample } else { &mut local }, demo, &path)
                                .and_then(|db| request.evaluate(db));
                        let _ = reply.send(result);
                    }
                    Job::Basket(demo, request, reply) => {
                        let result =
                            database(if demo { &mut sample } else { &mut local }, demo, &path)
                                .and_then(|db| request.evaluate(db))
                                .map(Arc::new);
                        let _ = reply.send(result);
                    }
                    Job::SpotReplay(request, reply) => {
                        let _ = reply.send(request.evaluate().map(Arc::new));
                    }
                    Job::Recipes(demo, source, reply) => {
                        let _ = reply.send(source.read(demo));
                    }
                    Job::CheckHistory(demo, experiment, reply) => {
                        // Never open or initialize a writable database for inspection.
                        let result = if demo {
                            experiment.inspect(artha_data::ReplayInput::Demo)
                        } else {
                            workspace_path(&path).and_then(|file| {
                                experiment.inspect(artha_data::ReplayInput::Workspace(&file))
                            })
                        };
                        let _ = reply.send(result);
                    }
                    Job::Evaluate(demo, experiment, reply) => {
                        let result =
                            database(if demo { &mut sample } else { &mut local }, demo, &path)
                                .and_then(|db| experiment.evaluate(db))
                                .map(Arc::new);
                        let _ = reply.send(result);
                    }
                    Job::Summary(demo, book, reply) => {
                        let result = (|| {
                            let workspace = (!demo).then(|| workspace_path(&path)).transpose()?;
                            let db =
                                database(if demo { &mut sample } else { &mut local }, demo, &path)?;
                            Summary::load(db, book, workspace.as_deref())
                        })();
                        let _ = reply.send(result);
                    }
                    Job::Preview(demo, observation, reply) => {
                        let result =
                            database(if demo { &mut sample } else { &mut local }, demo, &path)
                                .and_then(|db| observation.preview(db));
                        let _ = reply.send(result);
                    }
                    Job::Export(preview, destination, reply) => {
                        let _ = reply.send(preview.export(&destination));
                    }
                    Job::Chart(view, edit, reply) => {
                        let _ = reply.send(
                            database(
                                if view.demo { &mut sample } else { &mut local },
                                view.demo,
                                &path,
                            )
                            .and_then(|db| read(db, &view, edit)),
                        );
                    }
                    Job::Screen(demo, request, reply) => {
                        if request.cancelled() {
                            continue;
                        }
                        let _ =
                            reply.send(screen_read(&mut sample, demo, &path, |db| request.run(db)));
                    }
                    Job::ScreenLists(demo, ticket, reply) => {
                        if ticket.strong_count() > 0 {
                            let _ = reply.send(screen_read(
                                &mut sample,
                                demo,
                                &path,
                                Database::watchlists,
                            ));
                        }
                    }
                    Job::Research(query, reply) => {
                        let result = if matches!(query.panel, Panel::Movers | Panel::Breadth)
                            || (query.panel == Panel::Calendar && query.form.calendar.watch)
                        {
                            database(
                                if query.demo { &mut sample } else { &mut local },
                                query.demo,
                                &path,
                            )
                            .and_then(|db| query.read(Some(db)))
                        } else {
                            query.read(None)
                        };
                        let _ = reply.send(result);
                    }
                    Job::Presets(demo, save, reply) => {
                        let _ = reply.send(presets(demo, &path, &mut demo_views, save));
                    }
                }
            }
        })?;
    Ok(tx)
}

fn workspace_path(path: &Option<PathBuf>) -> Result<PathBuf> {
    path.clone().map_or_else(artha_data::default_path, Ok)
}

fn presets(
    demo: bool,
    path: &Option<PathBuf>,
    demo_views: &mut Option<Views>,
    save: Option<SavedView>,
) -> Result<Vec<SavedView>> {
    let local;
    let store = if demo {
        if demo_views.is_none() {
            *demo_views = Some(Views::memory()?);
        }
        demo_views
            .as_ref()
            .expect("initialized in-memory collection")
    } else {
        let path = workspace_path(path)?;
        local = if save.is_some() {
            Views::open_for(&path)?
        } else {
            let Some(store) = Views::existing_for(&path)? else {
                return Ok(Vec::new());
            };
            store
        };
        &local
    };
    if let Some(view) = save {
        store.save(&view)?;
        store
            .list()
            .context("Chart saved, but the list could not be refreshed")
    } else {
        store.list()
    }
}

// Neither a scan nor the list chooser may create or adopt a local workspace,
// even when the Desk failed to open its writable connection.
fn screen_read<T>(
    sample: &mut Option<Database>,
    demo: bool,
    path: &Option<PathBuf>,
    read: impl FnOnce(&Database) -> Result<T>,
) -> Result<T> {
    if demo {
        read(database(sample, true, path)?)
    } else {
        read(&Database::open_read_only(workspace_path(path)?)?)
    }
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
            Database::open(workspace_path(path)?)?
        });
    }
    Ok(slot.as_ref().expect("database was initialized"))
}

fn read(db: &Database, view: &View, edit: Edit) -> Response {
    let mut snapshot = Snapshot::default();
    let mut locate = None;
    let mut inspect_date = None;
    match edit {
        Edit::Browse => {}
        Edit::Locate(symbol, date) => {
            locate = Some(symbol);
            inspect_date = date;
        }
        Edit::Recall(target) => {
            target.validate()?;
            snapshot.recalled = Some(target);
        }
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
    snapshot.inventory = db.instruments()?;
    snapshot.total = snapshot.inventory.len();
    let target = locate
        .as_ref()
        .or_else(|| snapshot.recalled.as_ref().map(|v| &v.instrument));
    // A watchlist may contain symbols before their prices are imported.
    let mut names: Vec<_> = if view.watched && target.is_none() {
        watch.iter().collect()
    } else {
        snapshot.inventory.iter().collect()
    };
    if target.is_none() {
        names.retain(|s| s.contains(&view.query));
    }
    names.sort_by(|a, b| {
        b.starts_with("NSE:")
            .cmp(&a.starts_with("NSE:"))
            .then(a.cmp(b))
    });
    snapshot.matched = names.len();
    snapshot.at = if let Some(target) = target {
        names
            .iter()
            .position(|name| *name == target)
            .with_context(|| format!("No local bars for {target}; chart unchanged"))?
    } else {
        view.index.min(names.len().saturating_sub(1))
    };
    let start = snapshot.at / PAGE * PAGE;
    for (i, symbol) in names.into_iter().enumerate().skip(start).take(PAGE) {
        let symbol = symbol.clone();
        let bars = if snapshot.at == i {
            db.bars(&symbol)?
        } else {
            db.recent_bars(&symbol, crate::desk::TAIL)?
        };
        let close = bars.last().map(|b| b.close_paise);
        let change = bars
            .last_chunk::<2>()
            .map(|[a, b]| (b.close_paise - a.close_paise) as f64 * 100. / a.close_paise as f64);
        let trend = bars[bars.len().saturating_sub(TREND)..]
            .iter()
            .map(|b| b.close_paise)
            .collect();
        let closes = crate::desk::closes(&bars);
        if snapshot.at == i {
            if let Some(when) = inspect_date.as_ref() {
                snapshot.inspect = bars
                    .binary_search_by(|b| b.date.cmp(when))
                    .ok()
                    .filter(|&at| bars.len() - at <= crate::desk::TAIL);
                if snapshot.inspect.is_none() {
                    snapshot.notice = Some(format!(
                        "No visible bar for {when}; showing latest stored close."
                    ));
                }
            }
            snapshot.brief = view.links.brief(view.demo, &symbol);
            if let Some(last) = bars.last() {
                snapshot.company = view.company.read(view.demo, &symbol, &last.date);
            }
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
            closes,
        });
    }
    if let Some(peer) = &view.peer {
        let values = db.recent_bars(peer, crate::desk::TAIL)?;
        snapshot.peer = Some((peer.clone(), crate::desk::closes(&values)));
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board_navigation_targets_an_exact_observation_or_reports_it_missing() {
        let db = Database::memory().unwrap();
        db.load_demo().unwrap();
        let view = View {
            demo: true,
            ..Default::default()
        };
        let load = |date: &str| {
            read(
                &db,
                &view,
                Edit::Locate("NSE:GAMMA".into(), Some(date.into())),
            )
            .unwrap()
        };
        let found = load("2025-05-05");
        assert_eq!(found.bars[found.inspect.unwrap()].date, "2025-05-05");
        let missing = load("2025-05-04");
        assert!(missing.inspect.is_none());
        assert!(missing.notice.unwrap().contains("2025-05-04"));
    }

    #[test]
    fn launcher_escapes_the_filter_and_can_compare_beyond_the_page() {
        let db = Database::memory().unwrap();
        let row = artha_domain::Bar {
            instrument: "NSE:TEST".into(),
            date: "2025-04-02".into(),
            open_paise: 100,
            high_paise: 100,
            low_paise: 100,
            close_paise: 100,
            volume: 1,
        };
        let bars: Vec<_> = (0..12)
            .map(|n| Bar {
                instrument: format!("NSE:SYMBOL{n:02}"),
                ..row.clone()
            })
            .collect();
        db.import_bars(&bars, "local fixture").unwrap();
        let view = View {
            query: "SYMBOL00".into(),
            peer: Some("NSE:SYMBOL01".into()),
            ..Default::default()
        };
        let filtered = read(&db, &view, Edit::Browse).unwrap();
        assert_eq!(filtered.page.len(), 1);
        assert_eq!(filtered.inventory.len(), 12);
        let selected = read(&db, &view, Edit::Locate("NSE:SYMBOL11".into(), None)).unwrap();
        assert_eq!(selected.selected().unwrap().symbol, "NSE:SYMBOL11");
        assert_eq!(selected.comparison().unwrap().0, "NSE:SYMBOL01");
        assert_eq!(selected.comparison().unwrap().1.len(), 1);
        assert!(read(&db, &view, Edit::Locate("NSE:SYMBOL".into(), None)).is_err());
    }

    #[test]
    fn presets_are_insert_only_isolated_and_not_created_on_browse() {
        use artha_views::{ChartStyle, views_path};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("market.db");
        let sidecar = views_path(&path).unwrap();
        let target = SavedView::new("focus", "NSE:ALPHA", 20, ChartStyle::Line).unwrap();
        let worker = spawn(Some(path.clone())).unwrap();
        let request = |demo, save| {
            let (tx, mut rx) = oneshot::channel();
            worker.send(Job::Presets(demo, save, tx)).unwrap();
            for _ in 0..500 {
                if let Some(result) = rx.try_recv().unwrap() {
                    return result;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("preset worker timeout")
        };
        assert!(request(false, None).unwrap().is_empty());
        assert_eq!(
            request(true, Some(target.clone())).unwrap(),
            std::slice::from_ref(&target)
        );
        assert!(request(false, None).unwrap().is_empty());
        assert!(!path.exists() && !sidecar.exists());
        request(false, Some(target.clone())).unwrap();
        assert!(sidecar.exists());
        let conflict = SavedView::new("focus", "NSE:BETA", 60, ChartStyle::Candles).unwrap();
        assert!(request(false, Some(conflict)).is_err());
        let reopened = Views::existing_for(&path).unwrap().unwrap();
        assert_eq!(reopened.open("focus").unwrap(), target);
    }

    #[test]
    fn recall_bypasses_filters_but_never_substitutes_a_partial_match() {
        use artha_views::ChartStyle;
        let db = Database::memory().unwrap();
        db.load_demo().unwrap();
        let view = View {
            demo: true,
            watched: true,
            query: "ALPHA".into(),
            index: 42,
            ..Default::default()
        };
        let target = SavedView::new("focus", "NSE:GAMMA", 20, ChartStyle::Line).unwrap();
        let result = read(&db, &view, Edit::Recall(target.clone())).unwrap();
        assert_eq!(result.selected().unwrap().symbol, target.instrument);
        assert_eq!(result.recalled, Some(target));
        let missing = SavedView::new("focus", "NSE:GAM", 20, ChartStyle::Line).unwrap();
        assert!(read(&db, &view, Edit::Recall(missing)).is_err());
    }

    #[test]
    fn confirmed_price_paths_preserve_provenance_and_roll_back_late_failures() -> Result<()> {
        use std::fs;

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("daily prices.csv");
        let db = Database::memory()?;
        let view = View::default();
        let request = |p: &std::path::Path| read(&db, &view, Edit::Import(p.to_owned()));

        assert!(request(&path).is_err());
        assert!(request(dir.path()).is_err());
        assert!(db.instruments()?.is_empty());
        let first = "NSE:ONE,2025-01-02,100,105,98,101,5,fixture-A";
        let second = "NSE:TWO,2025-01-02,20,25,18,20,1,fixture-B";
        fs::write(&path, format!("{}\n{first}\n", artha_data::CSV_HEADER))?;
        let imported = request(&path)?;
        assert_eq!(imported.notice.as_deref(), Some("1 added  ·  0 duplicates"));
        assert_eq!(imported.sources, ["fixture-A"]);
        assert_eq!(
            request(&path)?.notice.as_deref(),
            Some("0 added  ·  1 duplicates")
        );

        // A late failure rolls back both a new bar and duplicate provenance.
        let duplicate = first.replace("fixture-A", "other-batch");
        for bad in ["malformed", "NSE:ONE,2025-01-02,100,105,98,103,5,conflict"] {
            fs::write(
                &path,
                format!("{}\n{second}\n{duplicate}\n{bad}\n", artha_data::CSV_HEADER),
            )?;
            assert!(request(&path).is_err());
            assert_eq!(db.instruments()?, ["NSE:ONE"]);
            assert_eq!(db.sources("NSE:ONE")?, ["fixture-A"]);
            assert_eq!(db.bars("NSE:ONE")?[0].close_paise, 10100);
        }
        Ok(())
    }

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
