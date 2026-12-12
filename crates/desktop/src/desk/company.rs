//! Offline issuer research. The DB worker reads explicit, bounded CSV inputs.
//! URLs in news metadata stay inert: no browser, WebView or HTTP request.
use super::super::{Action, Desk, Edit};
use artha_domain::validate_date;
use artha_research::{
    HeadlineIndex, HeadlinePage, Scope,
    statements::{self, Financials, Frequency, StatementKind, Unit},
};
use gpui::{ClipboardItem, Context, KeyDownEvent};
use std::{path::PathBuf, sync::Arc};

const DEMO_FINANCIALS: &str = include_str!("../../../research/fixtures/statements.csv");
const DEMO_NEWS: &str = include_str!("../../../research/fixtures/headlines.csv");
pub const HEADLINES: usize = 8;

#[derive(Clone, Copy, Default, Eq, PartialEq)]
pub enum Section {
    #[default]
    Overview,
    Financials,
    News,
}

impl Section {
    pub const fn prompt(self) -> &'static str {
        match self {
            Self::Overview => "Import price CSV",
            Self::Financials => "Choose financial statements CSV",
            Self::News => "Choose headline references CSV",
        }
    }

    pub const fn button(self) -> &'static str {
        match self {
            Self::Overview => "Open CSV",
            Self::Financials => "Statements CSV",
            Self::News => "Headlines CSV",
        }
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    Section(Section),
    Statement(StatementKind),
    Frequency(Frequency),
    Scope(Scope),
    Unit(Unit),
    Position(usize),
    SelectLine(usize),
    StartCutoff,
    ResetCutoff,
    ClearSource,
    CopyUrl,
    ToggleDigest,
    OpenHeadline(usize),
    ShowSession(usize),
}

pub struct Reader {
    pub section: Section,
    pub statement: StatementKind,
    pub unit: Unit,
    pub position: usize,
    pub line: usize,
    pub editing: Option<String>,
    pub copied: bool,
    pub events: bool,
}

impl Default for Reader {
    fn default() -> Self {
        Self {
            section: Section::Overview,
            statement: StatementKind::IncomeStatement,
            unit: Unit::Lakh,
            position: 0,
            line: 0,
            editing: None,
            copied: false,
            events: false,
        }
    }
}

impl Reader {
    pub fn open(&mut self, section: Section) {
        self.section = section;
        self.position = 0;
        self.editing = None;
        self.copied = false;
    }
}

#[derive(Clone)]
pub struct Inputs {
    pub financial_file: Option<PathBuf>,
    pub news_file: Option<PathBuf>,
    pub scope: Scope,
    pub frequency: Frequency,
    pub cutoff: Option<String>,
    // The parsed index is immutable across paging and symbol changes.
    news: Option<Arc<HeadlineIndex>>,
}

impl Default for Inputs {
    fn default() -> Self {
        Self {
            financial_file: None,
            news_file: None,
            scope: Scope::Consolidated,
            frequency: Frequency::Quarterly,
            cutoff: None,
            news: None,
        }
    }
}

#[derive(Default)]
pub struct Company {
    pub symbol: String,
    pub cutoff: String,
    pub financials: Option<Result<Financials, String>>,
    pub news: Option<Result<Arc<HeadlineIndex>, String>>,
}

impl Company {
    pub fn page(&self, position: usize) -> Option<Result<HeadlinePage, String>> {
        let offset = position / HEADLINES * HEADLINES;
        self.news.as_ref().map(|result| match result {
            Err(e) => Err(e.clone()),
            Ok(index) => index
                .page(&self.symbol, &self.cutoff, offset, HEADLINES)
                .map_err(|e| format!("{e:#}")),
        })
    }
}

impl Inputs {
    pub fn read(&self, demo: bool, symbol: &str, close: &str) -> Company {
        let cutoff = self.cutoff.as_deref().unwrap_or(close);
        let financials = if demo {
            Some(statements::financials_csv(
                DEMO_FINANCIALS,
                symbol,
                cutoff,
                self.scope,
                self.frequency,
            ))
        } else {
            self.financial_file.as_ref().map(|path| {
                statements::financials(path, symbol, cutoff, self.scope, self.frequency)
            })
        }
        .map(|result| result.map_err(|err| format!("{err:#}")));
        let news = if demo {
            // Never adopt an index originating in a local workspace.
            Some(HeadlineIndex::from_csv(DEMO_NEWS).map(Arc::new))
        } else {
            self.news_file.as_ref().map(|file| {
                self.news
                    .clone()
                    .map_or_else(|| HeadlineIndex::load(file).map(Arc::new), Ok)
            })
        }
        .map(|result| result.map_err(|err| format!("{err:#}")));
        Company {
            symbol: symbol.into(),
            cutoff: cutoff.into(),
            financials,
            news,
        }
    }

    fn set_file(&mut self, section: Section, path: Option<PathBuf>) {
        match section {
            Section::Overview => (),
            Section::Financials => self.financial_file = path,
            Section::News => {
                self.news_file = path;
                self.news = None;
            }
        }
    }
}

impl Desk {
    pub fn company_loaded(&mut self) {
        let reader = &mut self.controls.reader;
        if self.data.inventory.is_empty() {
            reader.open(Section::Overview);
        }
        reader.position = 0;
        reader.copied = false;
        reader.editing = None;
        if !self.view.demo {
            Arc::make_mut(&mut self.view.company).news = self
                .data
                .company
                .news
                .as_ref()
                .and_then(|n| n.as_ref().ok())
                .cloned();
        }
    }

    pub fn company_file(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.view.demo || self.loading {
            return;
        }
        Arc::make_mut(&mut self.view.company).set_file(self.controls.reader.section, path);
        self.load(Edit::Browse, cx);
    }

    pub fn reload_desk(&mut self, cx: &mut Context<Self>) {
        Arc::make_mut(&mut self.view.company).news = None;
        self.load(Edit::Browse, cx);
    }

    pub fn company_command(&mut self, cmd: Command, cx: &mut Context<Self>) {
        if self.loading
            || self.picking
            || self.pane.is_some()
            || self.explorer.panel.is_some()
            || self.presets.open
        {
            return;
        }
        let reader = &mut self.controls.reader;
        let settings = Arc::make_mut(&mut self.view.company);
        self.error = None;
        reader.copied = false;
        reader.editing = None;
        match cmd {
            Command::Section(section) => {
                self.controls.expanded = false;
                self.searching = false;
                reader.open(section);
            }
            Command::OpenHeadline(index) => {
                reader.open(Section::News);
                reader.position = index;
            }
            Command::ShowSession(index) => {
                if let Some(back) = self.data.bars.len().checked_sub(index.saturating_add(1))
                    && let Some(range) = crate::chart::RANGES.iter().position(|&n| n >= back)
                {
                    self.range = self.range.max(range);
                    let n = self
                        .data
                        .bars
                        .len()
                        .min(crate::chart::RANGES[self.range] + 1);
                    reader.open(Section::Overview);
                    self.cursor = Some(n - 1 - back);
                }
            }
            Command::Statement(kind) => {
                reader.statement = kind;
                reader.line = 0;
            }
            Command::Frequency(frequency) => {
                settings.frequency = frequency;
                self.load(Edit::Browse, cx);
            }
            Command::Scope(scope) => {
                settings.scope = scope;
                self.load(Edit::Browse, cx);
            }
            Command::Unit(unit) => reader.unit = unit,
            Command::Position(index) => reader.position = index,
            Command::SelectLine(index) => reader.line = index,
            Command::StartCutoff => reader.editing = Some(String::new()),
            Command::ResetCutoff => {
                settings.cutoff = None;
                self.load(Edit::Browse, cx);
            }
            Command::ClearSource => self.company_file(None, cx),
            Command::ToggleDigest => reader.events = !reader.events,
            Command::CopyUrl => {
                if let Some(Ok(page)) = self.data.company.page(reader.position)
                    && let Some(row) = page.rows.get(reader.position.saturating_sub(page.offset))
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(row.link.clone()));
                    reader.copied = true;
                }
            }
        }
        cx.notify();
    }

    pub fn company_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let cmd = k.modifiers.control || k.modifiers.platform;
        let key = k.key.as_str();
        let reader = &mut self.controls.reader;
        if let Some(text) = reader.editing.as_mut() {
            match (cmd, key) {
                (false, "escape") => {
                    reader.editing = None;
                    self.error = None;
                }
                (false, "backspace" | "delete") => {
                    text.pop();
                    self.error = None;
                }
                (false, "enter") => {
                    if validate_date(text).is_err() {
                        self.error =
                            Some("Enter a valid YYYY-MM-DD cutoff, or press Esc to cancel.".into());
                    } else {
                        Arc::make_mut(&mut self.view.company).cutoff = reader.editing.take();
                        self.load(Edit::Browse, cx);
                    }
                }
                (true, "v") => {
                    if let Some(value) = cx.read_from_clipboard().and_then(|c| c.text())
                        && validate_date(value.trim()).is_ok()
                    {
                        *text = value.trim().into();
                    }
                }
                (true, "a") => text.clear(),
                (false, _) => {
                    let character = k.key_char.as_deref().unwrap_or(key);
                    if text.len() < 10
                        && character.len() == 1
                        && character.bytes().all(|b| b.is_ascii_digit() || b == b'-')
                    {
                        text.push_str(character);
                        self.error = None;
                    }
                }
                _ => return true,
            }
            cx.notify();
            return true;
        }
        if cmd || self.searching {
            return false;
        }
        let section = reader.section;
        let count = || match section {
            Section::News => self
                .data
                .company
                .page(reader.position)
                .and_then(Result::ok)
                .map_or(0, |page| page.total),
            Section::Financials => self
                .data
                .company
                .financials
                .as_ref()
                .and_then(|f| f.as_ref().ok())
                .map_or(0, |f| f.periods.len()),
            Section::Overview => 0,
        };
        let command = match key {
            "f" if !self.data.bars.is_empty() => Command::Section(Section::Financials),
            "n" if !self.data.bars.is_empty() => Command::Section(Section::News),
            _ if section == Section::Overview => return false,
            "escape" if self.error.is_none() => Command::Section(Section::Overview),
            "d" => Command::StartCutoff,
            "left" => Command::Position(reader.position.saturating_sub(1)),
            "right" => Command::Position((reader.position + 1).min(count().saturating_sub(1))),
            "i" if section == Section::Financials => {
                Command::Statement(StatementKind::IncomeStatement)
            }
            "b" if section == Section::Financials => {
                Command::Statement(StatementKind::BalanceSheet)
            }
            "c" if section == Section::Financials => Command::Statement(StatementKind::CashFlow),
            "q" if section == Section::Financials => Command::Frequency(Frequency::Quarterly),
            "a" if section == Section::Financials => Command::Frequency(Frequency::Annual),
            _ => return false,
        };
        self.action(Action::Company(command), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn prices_select_both_the_issuer_and_default_publication_cutoff() {
        let inputs = Inputs::default();
        let alpha = inputs.read(true, "NSE:ALPHA", "2025-05-09");
        let beta = inputs.read(true, "NSE:BETA", "2025-05-09");
        let page = alpha.page(0).unwrap().unwrap();
        assert_eq!(page.total, 3);
        assert_eq!(page.rows[0].instrument, "NSE:ALPHA");
        assert!(
            page.rows[0]
                .published_at_ist
                .starts_with("2025-05-09T12:40")
        );
        let page = beta.page(0).unwrap().unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.rows[0].instrument, "NSE:BETA");
        let report = alpha.financials.unwrap().unwrap();
        assert_eq!(report.instrument, "NSE:ALPHA");
        assert_eq!(report.periods[0].period_end, "2024-12-31");
        assert!(
            report
                .periods
                .iter()
                .all(|p| p.filed_on.as_str() <= "2025-05-09")
        );
        assert_eq!(beta.financials.unwrap().unwrap().instrument, "NSE:BETA");
        let missing = inputs.read(true, "BSE:123456", "2025-05-09");
        assert_eq!(missing.page(0).unwrap().unwrap().total, 0);
        assert!(missing.financials.unwrap().unwrap().periods.is_empty());
    }

    #[test]
    fn date_scope_and_frequency_choose_real_filings_without_backfilling() {
        let mut inputs = Inputs {
            cutoff: Some("2025-08-15".to_owned()),
            ..Default::default()
        };
        let issuer = inputs.read(true, "NSE:ALPHA", "2025-05-09");
        assert_eq!(issuer.page(0).unwrap().unwrap().total, 6);
        let original = issuer.financials.unwrap().unwrap();
        assert!(!original.periods[0].restated);
        inputs.cutoff = Some("2025-09-01".to_owned());
        let revised = inputs
            .read(true, "NSE:ALPHA", "2025-05-09")
            .financials
            .unwrap()
            .unwrap();
        assert!(revised.periods[0].restated);
        assert_eq!(
            revised.periods[0].period_end,
            original.periods[0].period_end
        );
        assert!(!revised.statement(StatementKind::CashFlow).available[0]);
        assert!(
            revised
                .statement(StatementKind::CashFlow)
                .lines
                .iter()
                .all(|l| l.values_paise[0].is_none())
        );
        inputs.scope = Scope::Standalone;
        inputs.frequency = Frequency::Annual;
        let annual = inputs
            .read(true, "NSE:ALPHA", "2025-05-09")
            .financials
            .unwrap()
            .unwrap();
        assert_eq!(annual.scope, Scope::Standalone);
        assert!(annual.periods.iter().all(|p| p.quarter.is_none()));
        assert_eq!(annual.periods[0].period_end, "2025-03-31");
    }

    #[test]
    fn local_indexes_are_read_only_scoped_and_invalidated_on_relink() {
        let dir = tempfile::tempdir().unwrap();
        let news = dir.path().join("issuer.csv");
        let mut inputs = Inputs::default();
        let issuer = |inputs: &Inputs| inputs.read(false, "NSE:ALPHA", "2025-05-09");
        let empty = issuer(&inputs);
        assert!(empty.page(0).is_none());
        assert!(empty.financials.is_none());
        fs::write(
            &news,
            DEMO_NEWS.replace("Synthetic filings", "Local publisher"),
        )
        .unwrap();
        inputs.set_file(Section::News, Some(news.clone()));
        let loaded = issuer(&inputs);
        assert_eq!(
            loaded.page(0).unwrap().unwrap().rows[0].publisher,
            "Local publisher"
        );
        inputs.news = loaded.news.unwrap().ok();
        fs::write(&news, "corrupt").unwrap();
        assert_eq!(issuer(&inputs).page(0).unwrap().unwrap().total, 3);
        assert_eq!(
            inputs
                .read(true, "NSE:ALPHA", "2025-05-09")
                .page(0)
                .unwrap()
                .unwrap()
                .rows[0]
                .publisher,
            "Synthetic filings"
        );
        inputs.set_file(Section::News, Some(news.clone()));
        inputs.set_file(Section::Financials, Some(news.clone()));
        let failed = issuer(&inputs);
        assert!(failed.page(0).unwrap().is_err());
        assert!(failed.financials.unwrap().is_err());
        inputs.set_file(Section::News, None);
        inputs.set_file(Section::Financials, None);
        assert!(issuer(&inputs).page(0).is_none());
        assert!(issuer(&inputs).financials.is_none());
        assert_eq!(fs::read_to_string(news).unwrap(), "corrupt");
    }
}
