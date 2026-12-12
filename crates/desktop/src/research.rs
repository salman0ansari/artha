//! Read-only research requests. Only a single validated, bounded input is
//! consumed per request; the UI never reads a file or queries SQLite directly.
use crate::desk::board::{CalendarFilter, Market, Navigation};
use anyhow::{Context, Result, ensure};
use artha_data::Database;
use artha_derivatives::Chain;
use artha_domain::{normalize_instrument, validate_date};
use artha_overview::{Observation, Overview};
use artha_research::{Event, Fundamental};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Breadth,
    Macro,
    Filings,
    Calendar,
    Options,
    Movers,
    Crypto,
}

impl Panel {
    pub fn market(self) -> bool {
        matches!(self, Self::Movers | Self::Breadth | Self::Macro)
    }

    // Movers and the full breadth table are two reads of the same
    // selected sector universe and cutoff, never two competing input forms.
    fn input_index(self) -> usize {
        match self {
            Self::Movers => Self::Breadth as usize,
            Self::Crypto => 5,
            panel => panel as usize,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Breadth => "Sector breadth",
            Self::Movers => "Market movers",
            Self::Crypto => "Crypto spot",
            Self::Macro => "Macro & flows",
            Self::Filings => "Company filings",
            Self::Calendar => "Event calendar",
            Self::Options => "Option chain",
        }
    }

    pub fn prompt(self) -> &'static str {
        match self {
            Self::Movers | Self::Breadth => "Choose sector mapping CSV",
            Self::Macro => "Choose observations CSV",
            Self::Crypto => "Choose crypto candles CSV",
            Self::Filings => "Choose fundamentals CSV",
            Self::Calendar => "Choose calendar CSV",
            Self::Options => "Choose options CSV",
        }
    }

    pub fn fields(self) -> &'static [Field] {
        use Field::*;
        match self {
            Self::Movers | Self::Breadth | Self::Macro => &[AsOf],
            Self::Calendar => &[AsOf, Through],
            Self::Crypto => &[FromUtc, ThroughUtc],
            Self::Filings => &[Instrument, AsOf],
            Self::Options => &[Instrument, AsOf, Rate, Yield],
        }
    }

    fn fixture(self) -> &'static [u8] {
        match self {
            Self::Movers | Self::Breadth => {
                include_bytes!("../../overview/tests/fixtures/sectors.csv")
            }
            Self::Macro => include_bytes!("../../overview/tests/fixtures/observations.csv"),
            Self::Filings => include_bytes!("../../research/fixtures/fundamentals.csv"),
            Self::Crypto => artha_crypto::DEMO_CSV.as_bytes(),
            Self::Calendar => include_bytes!("../fixtures/calendar.csv"),
            Self::Options => include_bytes!("../../derivatives/fixtures/options.csv"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    AsOf,
    Through,
    Instrument,
    Rate,
    Yield,
    FromUtc,
    ThroughUtc,
}

impl Field {
    pub fn label(self) -> &'static str {
        match self {
            Self::FromUtc => "From UTC",
            Self::ThroughUtc => "Through UTC",
            Self::AsOf => "As of  ·  IST",
            Self::Through => "Through  ·  IST",
            Self::Instrument => "Instrument",
            Self::Rate => "Risk-free rate  %",
            Self::Yield => "Dividend yield  %",
        }
    }

    pub fn placeholder(self) -> &'static str {
        match self {
            Self::AsOf | Self::Through => "YYYY-MM-DD",
            Self::FromUtc | Self::ThroughUtc => "YYYY-MM-DD or ISO UTC",
            Self::Instrument => "NSE:…  or  BSE:…",
            Self::Rate => "−100 to 100",
            Self::Yield => "0 to 100",
        }
    }

    fn accepts(self, value: &str) -> bool {
        let (max, extra) = match self {
            Self::AsOf | Self::Through => (10, "-"),
            Self::FromUtc | Self::ThroughUtc => (20, "-:TZtz"),
            Self::Instrument => (28, ":&_.-"),
            Self::Rate => (14, ".-"),
            Self::Yield => (14, "."),
        };
        value.len() <= max
            && value.bytes().all(|b| {
                b.is_ascii_digit()
                    || extra.as_bytes().contains(&b)
                    || (self == Self::Instrument && b.is_ascii_alphabetic())
            })
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Form {
    pub path: Option<PathBuf>,
    pub calendar: CalendarFilter,
    pub crypto_key: Option<String>,
    values: [String; 7],
}

impl Form {
    pub(crate) fn initial(panel: Panel, demo: bool, symbol: &str, close_date: &str) -> Self {
        use Field::*;
        let mut form = Self::default();
        if demo {
            form.values[Instrument as usize] = "NSE:ALPHA".into();
            form.values[AsOf as usize] = if panel.market() {
                "2025-05-09"
            } else {
                "2025-08-15"
            }
            .into();
            form.values[Through as usize] = "2025-09-30".into();
            form.values[Rate as usize] = "5".into();
            form.values[Yield as usize] = "0".into();
        } else {
            form.values[Instrument as usize] = symbol.into();
            form.values[AsOf as usize] = close_date.into();
        }
        form
    }

    pub(crate) fn link_symbol(&mut self, symbol: &str) {
        self.values[Field::Instrument as usize] = symbol.to_owned();
    }

    pub fn value(&self, field: Field) -> &str {
        &self.values[field as usize]
    }

    fn complete(&self, panel: Panel, demo: bool) -> bool {
        (demo || self.path.is_some())
            && (panel == Panel::Crypto || panel.fields().iter().all(|f| !self.value(*f).is_empty()))
    }
}

pub enum Sheet {
    Crypto(crate::desk::crypto::Collection),
    Movers(Box<Market>),
    Breadth(Overview),
    Macro(Vec<Observation>),
    Filings(Vec<Fundamental>),
    Calendar(Vec<Event>),
    Options(Chain),
}

impl Sheet {
    pub fn len(&self, members: bool) -> usize {
        match self {
            Self::Movers(r) => r.report.active.len(),
            Self::Crypto(r) => r.markets.len(),
            Self::Breadth(r) if members => r.rows.len(),
            Self::Breadth(r) => r.sectors.len(),
            Self::Macro(rows) => rows.len(),
            Self::Filings(rows) => rows.len(),
            Self::Calendar(rows) => rows.len(),
            Self::Options(chain) => chain.rows.len(),
        }
    }
}

pub struct Query {
    pub panel: Panel,
    pub form: Form,
    pub demo: bool,
}

impl Query {
    pub fn read(&self, db: Option<&Database>) -> Result<Sheet> {
        if self.panel == Panel::Crypto {
            return crate::desk::crypto::Collection::read(&self.form, self.demo).map(Sheet::Crypto);
        }
        if self.demo {
            ensure!(
                self.form.path.is_none(),
                "Local files are unavailable in the demo."
            );
            // The same path-only validators serve local files and bundled examples.
            // No persistent fixture cache, working-directory lookup or user data.
            let mut dir = tempfile::Builder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                dir.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let dir = dir.prefix("artha-example-").tempdir()?;
            let mut file = tempfile::NamedTempFile::new_in(dir.path())?;
            file.write_all(self.panel.fixture())?;
            self.parse(file.path(), db)
        } else {
            self.parse(
                self.form
                    .path
                    .as_deref()
                    .context("Choose a local CSV first.")?,
                db,
            )
        }
    }

    fn parse(&self, path: &Path, db: Option<&Database>) -> Result<Sheet> {
        use Field::*;
        let as_of = self.form.value(AsOf);
        validate_date(as_of).context("As of")?;
        let instrument = || normalize_instrument(self.form.value(Instrument));
        match self.panel {
            Panel::Crypto => unreachable!("separate UTC spot reader"),
            Panel::Movers | Panel::Breadth => {
                // A common prior session requires only the final two eligible
                // observations per instrument. Never collect all price history.
                let mut bars = Vec::new();
                let db = db.context("Missing price workspace")?;
                db.for_each_history(|history| {
                    let end = history.partition_point(|b| b.date.as_str() <= as_of);
                    bars.extend_from_slice(&history[end.saturating_sub(2)..end]);
                    ensure!(
                        bars.len() <= 1_000_000,
                        "Too many observations for this universe."
                    );
                    Ok(())
                })?;
                if self.panel == Panel::Movers {
                    let movers = artha_overview::movers(&bars, path, as_of, 30)?;
                    Ok(Sheet::Movers(Box::new(Market::read(db, movers)?)))
                } else {
                    Ok(Sheet::Breadth(artha_overview::overview(
                        &bars, path, as_of,
                    )?))
                }
            }
            Panel::Macro => Ok(Sheet::Macro(artha_overview::observations(path, as_of)?)),
            Panel::Filings => Ok(Sheet::Filings(artha_research::fundamentals(
                path,
                &instrument()?,
                as_of,
            )?)),
            Panel::Calendar => {
                let filter = self.form.calendar;
                let watch = if filter.watch {
                    Some(
                        db.context("Missing watchlist workspace")?
                            .watchlist(crate::store::WATCH)?,
                    )
                } else {
                    None
                };
                Ok(Sheet::Calendar(artha_research::calendar_filtered(
                    path,
                    as_of,
                    self.form.value(Through),
                    watch.as_deref(),
                    filter.kind.as_slice(),
                )?))
            }
            Panel::Options => {
                let pct = |field: Field| -> Result<f64> {
                    self.form
                        .value(field)
                        .parse()
                        .with_context(|| format!("Enter {} as a percentage", field.label()))
                };
                Ok(Sheet::Options(artha_derivatives::option_chain(
                    path,
                    &instrument()?,
                    as_of,
                    pct(Rate)?,
                    pct(Yield)?,
                )?))
            }
        }
    }
}

/// Keep inputs in memory per panel, never across demo/local boundaries.
/// Results are invalidated on edits, so old numbers cannot pick up new labels.
#[derive(Default)]
pub struct Explorer {
    pub links: crate::desk::Links,
    pub panel: Option<Panel>,
    forms: [Option<Form>; 6],
    pub crypto: crate::desk::crypto::Viewer,
    pub sheet: Option<Sheet>,
    pub field: Option<Field>,
    pub replace: bool,
    pub at: usize,
    pub members: bool,
    pub navigation: Navigation,
}

impl Explorer {
    pub fn enter(&mut self, panel: Option<Panel>, demo: bool, symbol: &str, date: &str) {
        let from_desk = self.panel.is_none();
        self.panel = panel;
        self.clear();
        self.field = None;
        self.members = false;
        if let Some(p) = panel {
            let form = self.forms[p.input_index()]
                .get_or_insert_with(|| Form::initial(p, demo, symbol, date));
            if from_desk && !symbol.is_empty() && p.fields().contains(&Field::Instrument) {
                form.link_symbol(symbol);
            }
        }
    }

    pub fn form(&self) -> &Form {
        self.forms[self.panel.expect("research panel").input_index()]
            .as_ref()
            .expect("initialized form")
    }

    fn form_mut(&mut self) -> &mut Form {
        self.forms[self.panel.expect("research panel").input_index()]
            .as_mut()
            .expect("initialized form")
    }

    pub fn clear(&mut self) {
        self.sheet = None;
        self.navigation = Navigation::default();
        self.crypto = Default::default();
        self.at = 0;
    }

    // Only successfully validated forms may become desk sources. Choosing
    // another file (including Clear) first removes the old association.
    pub fn link_result(&mut self, valid: bool) {
        let form = valid.then(|| self.form().clone());
        match self.panel {
            Some(Panel::Filings) => self.links.filings = form,
            Some(Panel::Calendar) => self.links.calendar = form,
            _ => return,
        }
        self.links.revision = self.links.revision.wrapping_add(1);
    }

    pub fn set_calendar(&mut self, filter: CalendarFilter) {
        self.clear();
        self.field = None;
        self.form_mut().calendar = filter;
    }

    pub fn clear_utc(&mut self) {
        self.form_mut().values[Field::FromUtc as usize].clear();
        self.form_mut().values[Field::ThroughUtc as usize].clear();
    }

    pub fn pin_crypto(&mut self, key: String) {
        self.form_mut().crypto_key = Some(key);
    }

    pub fn choose(&mut self, path: Option<PathBuf>) {
        if self.panel == Some(Panel::Crypto) {
            self.form_mut().crypto_key = None;
            self.crypto = Default::default();
        }
        self.link_result(false);
        self.clear();
        self.field = None;
        self.form_mut().path = path;
    }

    pub fn ready(&self, demo: bool) -> bool {
        self.panel.is_some_and(|p| self.form().complete(p, demo))
    }

    pub fn focus(&mut self, field: Field) {
        self.field = Some(field);
        self.replace = true;
    }

    pub fn cycle(&mut self, back: bool) {
        let fields = self.panel.expect("research panel").fields();
        let index = fields.iter().position(|f| Some(*f) == self.field);
        let n = fields.len();
        let next = if back {
            (index.unwrap_or(0) + n - 1) % n
        } else {
            index.map_or(0, |i| (i + 1) % n)
        };
        self.focus(fields[next]);
    }

    pub fn type_text(&mut self, input: Option<&str>) {
        let Some(f) = self.field else { return };
        let mut value = if self.replace {
            String::new()
        } else {
            self.form().value(f).to_owned()
        };
        if let Some(input) = input {
            if input.len() > 28 {
                return;
            }
            value.push_str(input);
            if !f.accepts(&value) {
                return;
            }
            value.make_ascii_uppercase();
        } else {
            value.pop();
        }
        self.form_mut().values[f as usize] = value;
        self.replace = false;
        self.clear();
    }

    pub fn count(&self) -> usize {
        match self.sheet.as_ref() {
            Some(Sheet::Movers(market)) => market.leaders(self.navigation.list).len(),
            Some(sheet) => sheet.len(self.members),
            None => 0,
        }
    }

    pub fn select(&mut self, index: usize) {
        self.at = index.min(self.count().saturating_sub(1));
        self.field = None;
    }
}

// Reserve room for the inspector and make keyboard and mouse paging agree.
pub fn page_size(height: f32) -> usize {
    ((height - 395.) / 41.).floor().clamp(4., 16.) as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{self, Job};
    use futures_channel::oneshot;

    fn demo(panel: Panel) -> Query {
        Query {
            panel,
            form: Form::initial(panel, true, "", ""),
            demo: true,
        }
    }

    #[test]
    fn one_worker_covers_all_five_examples_without_opening_local_data() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("unused.sqlite3");
        let tx = store::spawn(Some(path.clone())).unwrap();
        let request = |panel| {
            let (reply, mut answer) = oneshot::channel();
            tx.send(Job::Research(demo(panel), reply)).unwrap();
            for _ in 0..500 {
                if let Some(sheet) = answer.try_recv().unwrap() {
                    return sheet.unwrap();
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            panic!("research worker timeout")
        };
        let Sheet::Breadth(report) = request(Panel::Breadth) else {
            panic!()
        };
        assert_eq!(report.previous_session.as_deref(), Some("2025-05-08"));
        assert_eq!((report.breadth.compared(), report.sectors.len()), (4, 2));
        let Sheet::Macro(rows) = request(Panel::Macro) else {
            panic!()
        };
        assert_eq!(rows.last().unwrap().value, "3.1250");
        let Sheet::Filings(rows) = request(Panel::Filings) else {
            panic!()
        };
        assert_eq!(rows[0].filed_on, "2025-08-10");
        let Sheet::Calendar(rows) = request(Panel::Calendar) else {
            panic!()
        };
        assert_eq!(rows[0].event_date, "2025-08-28");
        let Sheet::Options(chain) = request(Panel::Options) else {
            panic!()
        };
        assert!(chain.rows[2].call.as_ref().unwrap().model.is_some());
        assert!(chain.rows[2].put.as_ref().unwrap().model.is_some());
        assert!(chain.rows[0].call.as_ref().unwrap().reason.is_some());
        assert!(!path.exists());
    }

    #[test]
    fn local_read_has_no_synthetic_fallback_and_rejects_wrong_files() {
        let mut q = Query {
            demo: false,
            ..demo(Panel::Macro)
        };
        assert!(q.read(None).is_err());
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(Panel::Macro.fixture()).unwrap();
        q.form.path = Some(file.path().to_owned());
        let Sheet::Macro(rows) = q.read(None).unwrap() else {
            panic!()
        };
        assert_eq!(rows.len(), 3);
        q.panel = Panel::Calendar;
        assert!(q.read(None).is_err());
        q.demo = true;
        assert!(q.read(None).is_err());
        assert_eq!(std::fs::read(file.path()).unwrap(), Panel::Macro.fixture());
    }

    #[test]
    fn changing_a_cutoff_invalidates_results_and_selects_only_known_versions() {
        let mut state = Explorer::default();
        state.enter(Some(Panel::Filings), true, "", "");
        state.sheet = Some(demo(Panel::Filings).read(None).unwrap());
        state.select(usize::MAX);
        assert_eq!(state.at, 1);
        state.cycle(true);
        assert_eq!(state.field, Some(Field::AsOf));
        state.type_text(Some("2025-09-01"));
        assert_eq!(state.count(), 0);
        assert_eq!(state.at, 0);
        let q = Query {
            form: state.form().clone(),
            ..demo(Panel::Filings)
        };
        let Sheet::Filings(rows) = q.read(None).unwrap() else {
            panic!()
        };
        assert_eq!(rows[0].filed_on, "2025-09-01");
        state.enter(Some(Panel::Calendar), true, "", "");
        assert_eq!(state.form().value(Field::AsOf), "2025-08-15");
        assert_eq!(page_size(620.), 5);
        assert_eq!(page_size(5000.), 16);
    }

    #[test]
    fn real_option_inputs_require_explicit_valid_assumptions() {
        let mut state = Explorer::default();
        state.enter(Some(Panel::Options), false, "NSE:ALPHA", "2025-08-15");
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(Panel::Options.fixture()).unwrap();
        state.choose(Some(file.path().to_owned()));
        assert!(!state.ready(false));
        assert!(state.form().value(Field::Rate).is_empty());
        assert!(state.form().value(Field::Yield).is_empty());
        let request = |s: &Explorer| {
            Query {
                panel: Panel::Options,
                form: s.form().clone(),
                demo: false,
            }
            .read(None)
        };
        assert!(request(&state).is_err());
        state.focus(Field::Rate);
        state.type_text(Some("-0.5"));
        state.cycle(false);
        state.type_text(Some("101"));
        assert!(request(&state).is_err());
        state.focus(Field::Yield);
        state.type_text(Some("0"));
        assert!(state.ready(false));
        let Sheet::Options(chain) = request(&state).unwrap() else {
            panic!()
        };
        assert_eq!((chain.risk_free_pct, chain.dividend_pct), (-0.5, 0.0));
    }
}
