//! The workspace is rendered by GPUI, including the price and volume canvas.
//! The optional Quotes tab is separate from local charts and ledger marks.
mod desk;
mod panels;
mod price_import;
#[cfg(feature = "upstox")]
mod quotes;
mod workspace;
use super::{
    Action, Desk,
    chart::{self, Plot, RANGES},
    store::{PAGE, Row},
};
use crate::research::Panel;
use crate::workspace::Pane;
use artha_domain::format_inr;
use artha_portfolio::Book;
use gpui::{
    Context, CursorStyle, Div, ExternalPaths, FontWeight, Window, div, prelude::*, px, relative,
    rgb,
};

pub const COPPER: u32 = 0xffb55c;
pub const UP: u32 = 0x39d5ab;
pub const DOWN: u32 = 0xff777d;
pub const GRID: u32 = 0x1f2b38;
const BASE: u32 = 0x0b1119;
const PANEL: u32 = 0x101925;
const EDGE: u32 = 0x2b3949;
const INK: u32 = 0xe2ebf5;
const MUTED: u32 = 0xb1c1d1;
const QUIET: u32 = 0x8da2b8;
const TINT: u32 = 0x342b22;
const MA: u32 = 0x7fbaff;
const SERIF: &str = if cfg!(target_os = "linux") {
    "DejaVu Serif"
} else {
    "Georgia"
};
const MONO: &str = if cfg!(target_os = "macos") {
    "Menlo"
} else if cfg!(target_os = "windows") {
    "Consolas"
} else {
    "DejaVu Sans Mono"
};

fn row() -> Div {
    div().flex().items_center()
}

fn col() -> Div {
    div().flex().flex_col()
}

fn label(text: impl Into<String>, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 5.))
        .text_color(rgb(color))
        .whitespace_nowrap()
        .child(text.into())
}

fn number(text: impl Into<String>, size: f32, color: u32) -> Div {
    label(text, size, color).font_family(MONO)
}

fn rule() -> Div {
    div().flex_none().w(px(1.)).h(px(18.)).bg(rgb(EDGE))
}

fn movement(change: Option<f64>) -> u32 {
    match change {
        Some(pct) if pct > 0. => UP,
        Some(pct) if pct < 0. => DOWN,
        _ => MUTED,
    }
}

fn percent(change: Option<f64>) -> String {
    change.map_or("—".into(), |pct| format!("{pct:+.2}%"))
}

// Indian digit groups: three digits at the right, then pairs.
fn volume(value: u64) -> String {
    let digits = value.to_string();
    let mut result = String::new();
    for (i, c) in digits.chars().enumerate() {
        let remaining = digits.len() - i;
        if i != 0 && remaining >= 3 && remaining % 2 == 1 {
            result.push(',');
        }
        result.push(c);
    }
    result
}

// Bar dates have been validated as YYYY-MM-DD by artha-domain.
fn date(iso: &str, year: bool) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let month = MONTHS[iso[5..7].parse::<usize>().unwrap() - 1];
    if year {
        format!("{} {month} {}", &iso[8..], &iso[..4])
    } else {
        format!("{} {month}", &iso[8..])
    }
}

#[derive(Clone, Copy)]
enum Tone {
    Primary,
    Secondary,
    Active,
    Quiet,
    Disabled,
}

fn button(
    id: &'static str,
    title: &'static str,
    action: Action,
    tone: Tone,
    cx: &Context<Desk>,
) -> impl IntoElement {
    let mut control = row()
        .id(id)
        .flex_none()
        .justify_center()
        .h(px(29.))
        .px(px(10.))
        .rounded(px(3.))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(title);
    control = match tone {
        Tone::Primary => control
            .bg(rgb(COPPER))
            .text_color(rgb(BASE))
            .hover(|s| s.bg(rgb(0xfbc490))),
        Tone::Secondary => control
            .border_1()
            .border_color(rgb(EDGE))
            .text_color(rgb(INK))
            .hover(|s| s.bg(rgb(EDGE))),
        Tone::Active => control
            .bg(rgb(TINT))
            .text_color(rgb(COPPER))
            .hover(|s| s.bg(rgb(0x453829))),
        Tone::Quiet => control
            .text_color(rgb(MUTED))
            .hover(|s| s.bg(rgb(EDGE)).text_color(rgb(INK))),
        Tone::Disabled => return control.text_color(rgb(QUIET)).opacity(0.5),
    };
    control
        .cursor_pointer()
        .active(|s| s.opacity(0.75))
        .on_click(cx.listener(move |desk, _, _, cx| desk.action(action, cx)))
}

fn choice(selected: bool) -> Tone {
    if selected { Tone::Active } else { Tone::Quiet }
}

fn wordmark() -> Div {
    row()
        .gap_3()
        .child(
            row()
                .gap(px(3.))
                .items_end()
                .children([8., 18., 13., 21.].map(|h| div().w(px(4.)).h(px(h)).bg(rgb(COPPER)))),
        )
        .child(label("ARTHA", 17., INK).font_weight(FontWeight::BOLD))
}

impl Desk {
    fn header(&self, width: f32, cx: &Context<Self>) -> Div {
        let demo = self.view.demo;
        let busy = self.loading || self.picking;
        let group = if self.pane.is_some() {
            None
        } else {
            self.explorer.panel
        };
        let ledger = matches!(self.pane, Some(Pane::Ledger(_)));
        let chart = group.is_none() && self.pane.is_none();
        let navigation = row()
            .gap_1()
            .child(button(
                "chart-tab",
                "Desk",
                Action::Panel(None),
                choice(chart || matches!(self.pane, Some(Pane::Report(_)))),
                cx,
            ))
            .child(button(
                "market-tab",
                "Market",
                Action::Panel(Some(Panel::Movers)),
                choice(group.is_some_and(Panel::market)),
                cx,
            ))
            .child(button(
                "research-tab",
                "Research",
                Action::Panel(Some(Panel::Filings)),
                choice(group.is_some_and(|p| !p.market() && p != Panel::Crypto)),
                cx,
            ))
            .child(button(
                "book-tab",
                "Portfolio",
                Action::Book(Book::Portfolio),
                choice(ledger),
                cx,
            ));
        let lab = matches!(self.pane, Some(Pane::Lab(_)));
        let navigation = navigation.when(width >= 1060. || lab, |s| {
            s.child(button(
                "lab-tab",
                "Strategy Lab",
                Action::Lab(crate::lab::Command::Open),
                choice(lab),
                cx,
            ))
        });
        let navigation = navigation.when(width >= 1080. || group == Some(Panel::Crypto), |s| {
            s.child(button(
                "crypto-tab",
                "Crypto",
                Action::Panel(Some(Panel::Crypto)),
                choice(group == Some(Panel::Crypto)),
                cx,
            ))
        });
        #[cfg(feature = "upstox")]
        let quotes = matches!(self.pane, Some(Pane::Quotes(_)));
        #[cfg(feature = "upstox")]
        let navigation = navigation.when(!demo, |s| {
            s.child(button(
                "quotes-tab",
                "Quotes",
                Action::Quotes,
                choice(quotes),
                cx,
            ))
        });
        let source = if demo {
            "Synthetic demo"
        } else {
            "Local  /  Not live"
        };
        #[cfg(feature = "upstox")]
        let source = if quotes {
            "Upstox  /  Snapshot"
        } else {
            source
        };
        let switch_busy = busy;
        #[cfg(feature = "upstox")]
        let switch_busy = switch_busy || self.quote_gate.busy();
        row()
            .w_full()
            .h(px(46.))
            .flex_none()
            .gap_3()
            .px(px(12.))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(EDGE))
            .justify_between()
            .child(
                row()
                    .gap_3()
                    .child(wordmark())
                    .child(rule())
                    .child(navigation),
            )
            .child(self.launch_field(width, cx))
            .child(
                row()
                    .gap_2()
                    .child(
                        label(
                            source.to_uppercase(),
                            11.,
                            if demo { COPPER } else { MUTED },
                        )
                        .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(rule())
                    .when(chart, |s| {
                        s.child(button(
                            "reload",
                            "Reload",
                            Action::Refresh,
                            if busy { Tone::Disabled } else { Tone::Quiet },
                            cx,
                        ))
                    })
                    .child(button(
                        "switch",
                        if demo { "Use local data" } else { "Try demo" },
                        Action::Switch,
                        if switch_busy {
                            Tone::Disabled
                        } else {
                            Tone::Secondary
                        },
                        cx,
                    ))
                    .when(!demo && chart, |s| {
                        s.child(button(
                            "import",
                            self.controls.reader.section.button(),
                            Action::Open,
                            if busy { Tone::Disabled } else { Tone::Primary },
                            cx,
                        ))
                    }),
            )
    }

    fn search(&self, cx: &Context<Self>) -> Div {
        let editing = self.searching;
        let empty = self.view.query.is_empty();
        let content = if empty && !editing {
            "Search symbol or exchange"
        } else {
            &self.view.query
        };
        let field = row()
            .id("symbol-search")
            .h_full()
            .flex_1()
            .min_w_0()
            .gap_2()
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|desk, _, _, cx| desk.action(Action::Search, cx)))
            .when(editing, |s| {
                s.on_mouse_down_out(cx.listener(|desk, _, _, cx| {
                    desk.searching = false;
                    cx.notify();
                }))
            })
            .child(label(content, 12., if empty { QUIET } else { INK }).truncate())
            .when(editing, |s| {
                s.child(div().h(px(15.)).w(px(1.)).bg(rgb(COPPER)))
            });
        row()
            .h(px(34.))
            .mx_4()
            .px_2()
            .gap_2()
            .rounded(px(3.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(if editing { COPPER } else { EDGE }))
            .flex_none()
            .child(field)
            .when(!empty || editing, |s| {
                s.child(button("clear", "Clear", Action::Clear, Tone::Quiet, cx))
            })
            .when(empty && !editing, |s| {
                s.child(number("Ctrl F", 11., MUTED).px_1())
            })
    }

    fn symbol_row(
        &self,
        item: &Row,
        index: usize,
        height: f32,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let active = self.data.at == index;
        let (exchange, symbol) = item.symbol.split_once(':').unwrap_or(("", &item.symbol));
        let color = movement(item.change);
        row()
            .id(("instrument", index))
            .h(px(height))
            .flex_none()
            .gap_3()
            .px_4()
            .border_l_2()
            .border_color(rgb(if active { COPPER } else { PANEL }))
            .when(active, |s| s.bg(rgb(TINT)))
            .when(!active, |s| s.hover(|s| s.bg(rgb(GRID))))
            .cursor_pointer()
            .on_click(cx.listener(move |desk, _, _, cx| desk.action(Action::Select(index), cx)))
            .child(
                col()
                    .min_w_0()
                    .flex_1()
                    .gap(px(3.))
                    .child(
                        label(symbol, 14., if active { COPPER } else { INK })
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate(),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(number(exchange, 10., MUTED))
                            .when(item.watched, |s| s.child(label("★", 11., COPPER))),
                    ),
            )
            .child(chart::sparkline(item.trend.clone(), color))
            .child(
                col()
                    .items_end()
                    .w(px(87.))
                    .gap(px(3.))
                    .child(
                        number(item.close.map_or("—".into(), format_inr), 13., INK)
                            .max_w_full()
                            .truncate(),
                    )
                    .child(
                        number(percent(item.change), 12., color)
                            .max_w_full()
                            .truncate(),
                    ),
            )
    }

    fn sidebar(&self, compact: bool, height: f32, cx: &Context<Self>) -> Div {
        let saved = &self.presets;
        let tabs = [
            (
                "all",
                "All",
                !saved.open && !self.view.watched,
                Some(self.data.total),
                Action::Watch(false),
            ),
            (
                "watchlist",
                "Watchlist",
                !saved.open && self.view.watched,
                Some(self.data.watched),
                Action::Watch(true),
            ),
            ("saved", "Saved", saved.open, None, Action::Presets),
        ];
        let tabs = row()
            .h(px(48.))
            .mx_4()
            .mb_3()
            .justify_between()
            .flex_none()
            .children(tabs.map(|(id, name, active, count, action)| {
                row()
                    .id(id)
                    .h_full()
                    .gap_2()
                    .cursor_pointer()
                    .border_b_2()
                    .border_color(rgb(if active { COPPER } else { PANEL }))
                    .hover(|s| s.border_color(rgb(MUTED)))
                    .on_click(cx.listener(move |desk, _, _, cx| desk.action(action, cx)))
                    .child(
                        label(name, 13., if active { INK } else { MUTED })
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .when_some(count, |s, n| {
                        s.child(number(
                            n.to_string(),
                            11.,
                            if active { COPPER } else { QUIET },
                        ))
                    })
            }));
        let start = if saved.open { saved.at } else { self.data.at } / PAGE * PAGE;
        let count = if saved.open {
            saved.rows.len()
        } else {
            self.data.matched
        };
        let end = (start + PAGE).min(count);
        let select = if saved.open {
            Action::PresetAt
        } else {
            Action::Select
        };
        // Keep all seven rows visible, including at the minimum window height.
        let row_height = ((height - 281.) / PAGE as f32).clamp(47., 68.);
        let symbols = col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .children(
                self.data
                    .page
                    .iter()
                    .enumerate()
                    .map(|(i, item)| self.symbol_row(item, start + i, row_height, cx)),
            )
            .when(self.data.page.is_empty(), |s| {
                s.child(
                    label(
                        if self.loading {
                            "Reading data…"
                        } else if !self.view.query.is_empty() {
                            "No results"
                        } else if self.view.watched {
                            "No watched symbols"
                        } else {
                            "No instruments"
                        },
                        13.,
                        MUTED,
                    )
                    .px_4()
                    .py_4(),
                )
            });
        let pagination = row()
            .flex_none()
            .justify_between()
            .px_4()
            .h(px(49.))
            .border_t_1()
            .border_color(rgb(EDGE))
            .child(number(
                if count == 0 {
                    "0 of 0".into()
                } else {
                    format!("{}–{end} of {count}", start + 1)
                },
                11.,
                MUTED,
            ))
            .child(
                row()
                    .gap_1()
                    .child(button(
                        "previous",
                        "←",
                        select(start.saturating_sub(PAGE)),
                        if start > 0 {
                            Tone::Secondary
                        } else {
                            Tone::Disabled
                        },
                        cx,
                    ))
                    .child(button(
                        "next",
                        "→",
                        select(end),
                        if end < count {
                            Tone::Secondary
                        } else {
                            Tone::Disabled
                        },
                        cx,
                    )),
            );
        let panel = col()
            .flex_none()
            .w(px(if compact { 271. } else { 303. }))
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(tabs);
        if saved.open {
            return panel
                .child(self.saved_rows(start, end, row_height, cx))
                .child(pagination);
        }
        panel
            .child(self.search(cx))
            .child(
                row()
                    .justify_between()
                    .px_4()
                    .h(px(40.))
                    .flex_none()
                    .child(label("SYMBOL", 10., QUIET))
                    .child(label("CLOSE  /  1D", 10., QUIET)),
            )
            .child(symbols)
            .child(pagination)
    }

    fn saved_rows(&self, start: usize, end: usize, height: f32, cx: &Context<Self>) -> Div {
        let menu = &self.presets;
        let empty = menu.name.is_empty();
        let enabled = !self.loading && !empty && !self.data.bars.is_empty();
        let input = row()
            .id("save-name")
            .flex_1()
            .min_w_0()
            .gap_1()
            .h_full()
            .px_2()
            .cursor(CursorStyle::IBeam)
            .rounded(px(3.))
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(if menu.editing { COPPER } else { EDGE }))
            .on_click(cx.listener(|d, _, _, cx| d.action(Action::NameChart, cx)))
            .child(
                label(
                    if empty { "Name this chart" } else { &menu.name },
                    12.,
                    if empty { QUIET } else { INK },
                )
                .truncate(),
            )
            .when(menu.editing, |s| {
                s.child(div().h(px(15.)).w(px(1.)).bg(rgb(COPPER)))
            });
        col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                row()
                    .h(px(34.))
                    .flex_none()
                    .mx_4()
                    .gap_2()
                    .child(input)
                    .child(button(
                        "save-chart",
                        "Save new",
                        Action::SaveChart,
                        if enabled {
                            Tone::Primary
                        } else {
                            Tone::Disabled
                        },
                        cx,
                    )),
            )
            .child(row().h(px(40.)).px_4().flex_none().child(label(
                if self.view.demo {
                    "SAVED  /  IN MEMORY"
                } else {
                    "SAVED  /  THIS WORKSPACE"
                },
                10.,
                QUIET,
            )))
            .when(end == 0, |s| {
                s.child(
                    label(
                        if self.loading {
                            "Loading…"
                        } else {
                            "No saved charts"
                        },
                        13.,
                        MUTED,
                    )
                    .px_4(),
                )
            })
            .children((start..end).map(|i| {
                let item = &menu.rows[i];
                let active = menu.at == i && !menu.editing;
                col()
                    .id(("saved-row", i))
                    .h(px(height))
                    .flex_none()
                    .justify_center()
                    .gap_1()
                    .px_4()
                    .border_l_2()
                    .border_color(rgb(if active { COPPER } else { PANEL }))
                    .when(active, |s| s.bg(rgb(TINT)))
                    .when(!active, |s| s.hover(|s| s.bg(rgb(GRID))))
                    .cursor_pointer()
                    .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Recall(i), cx)))
                    .child(label(&item.name, 14., if active { COPPER } else { INK }).truncate())
                    .child(
                        number(
                            format!("{} · {} · {}", item.instrument, item.sessions, item.style),
                            11.,
                            MUTED,
                        )
                        .truncate(),
                    )
            }))
    }

    fn quote(&self, item: &Row, compact: bool, cx: &Context<Self>) -> Div {
        let (exchange, symbol) = item.symbol.split_once(':').unwrap_or(("", &item.symbol));
        let identity = row()
            .gap_3()
            .min_w_0()
            .flex_1()
            .child(
                label(symbol, if compact { 21. } else { 25. }, INK)
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate(),
            )
            .child(
                label(exchange, 11., MUTED)
                    .px_2()
                    .py(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .border_color(rgb(EDGE)),
            )
            .child(button(
                "watch",
                if item.watched {
                    "★ Watching"
                } else {
                    "☆ Watch"
                },
                Action::Toggle,
                if self.loading {
                    Tone::Disabled
                } else if item.watched {
                    Tone::Active
                } else {
                    Tone::Secondary
                },
                cx,
            ));
        let mut top = row().gap_3().child(identity);
        if let Some(close) = item.close {
            top = top
                .child(
                    number(
                        format!("₹{}", format_inr(close)),
                        if compact { 19. } else { 23. },
                        INK,
                    )
                    .max_w(px(270.))
                    .truncate(),
                )
                .child(number(percent(item.change), 14., movement(item.change)))
                .child(label("1D", 11., QUIET));
        }
        let mut provenance = row()
            .gap_3()
            .child(label(self.data.provenance(), 11., COPPER))
            .child(label("Not live", 12., MUTED));
        if let Some(last) = self.data.bars.last() {
            provenance = provenance.child(rule()).child(label(
                format!("Last close  {}", date(&last.date, true)),
                12.,
                MUTED,
            ));
        }
        if !self.view.demo && !self.data.sources.is_empty() {
            provenance = provenance.child(rule()).child(
                label(
                    format!("Sources: {}", self.data.sources.join(", ")),
                    12.,
                    MUTED,
                )
                .truncate(),
            );
        }
        col().gap_2().flex_none().child(top).child(provenance)
    }

    fn chart_controls(&self, cx: &Context<Self>) -> Div {
        let mut ranges = row().gap_1().child(label("Sessions", 12., MUTED).mr_2());
        for (i, title) in ["5", "20", "60", "250"].into_iter().enumerate() {
            ranges = ranges.child(button(
                title,
                title,
                Action::Range(i),
                choice(i == self.range),
                cx,
            ));
        }
        row()
            .justify_between()
            .flex_none()
            .border_t_1()
            .border_color(rgb(EDGE))
            .pt_3()
            .child(ranges)
            .child(
                row()
                    .gap_1()
                    .child(button(
                        "candles",
                        "Candles",
                        Action::Candles(true),
                        choice(self.candles),
                        cx,
                    ))
                    .child(button(
                        "line",
                        "Line",
                        Action::Candles(false),
                        choice(!self.candles),
                        cx,
                    ))
                    .child(button(
                        "report",
                        "Report…",
                        Action::Report,
                        if self.loading {
                            Tone::Disabled
                        } else {
                            Tone::Secondary
                        },
                        cx,
                    )),
            )
    }

    fn inspection(&self, plot: &Plot, offset: usize, compact: bool) -> Div {
        let bar = &plot.bars()[offset];
        let color = if bar.close_paise >= bar.open_paise {
            UP
        } else {
            DOWN
        };
        let values = [
            ("O", format_inr(bar.open_paise), INK),
            ("H", format_inr(bar.high_paise), INK),
            ("L", format_inr(bar.low_paise), INK),
            ("C", format_inr(bar.close_paise), color),
            ("Vol", volume(bar.volume), INK),
        ];
        row()
            .justify_between()
            .gap_2()
            .flex_none()
            .h(px(25.))
            .child(number(
                date(&bar.date, true),
                12.,
                if self.cursor.is_some() { COPPER } else { MUTED },
            ))
            .children(values.map(|(title, value, color)| {
                row()
                    .gap_1()
                    .min_w_0()
                    .child(label(title, 11., QUIET))
                    .child(number(value, if compact { 11. } else { 12. }, color).truncate())
            }))
    }

    fn graph(&self, plot: Plot, cx: &Context<Self>) -> Div {
        self.graph_with_cursor(plot, true, cx)
    }

    fn graph_with_cursor(&self, plot: Plot, interactive: bool, cx: &Context<Self>) -> Div {
        let bars = plot.bars();
        let ticks = plot.ticks();
        let n = bars.len();
        let count = n.min(7);
        let cross_year = bars[0].date[..4] != bars[n - 1].date[..4];
        let dates = row()
            .justify_between()
            .flex_none()
            .h(px(30.))
            .mr(px(76.))
            .when(n == 1, |s| s.justify_center())
            .children((0..count).map(|i| {
                let index = i * (n - 1) / (count - 1).max(1);
                let d = &bars[index].date;
                let text = if cross_year {
                    format!("{} '{}", &date(d, false)[3..], &d[2..4])
                } else {
                    date(d, false)
                };
                number(text, 11., QUIET)
            }));
        // Price positions in Plot run from 8px to 80% minus 8px. A 16px
        // line box at either end puts each tick's baseline on that scale.
        let axis = col()
            .w(px(76.))
            .flex_none()
            .pl_2()
            .child(
                col()
                    .h(relative(0.80))
                    .justify_between()
                    .children(ticks.map(|v| number(format_inr(v), 11., QUIET).truncate())),
            )
            .child(label("VOL", 10., QUIET).mt_2());
        let canvas = div()
            .id("plot")
            .h_full()
            .min_w_0()
            .flex_1()
            .when(interactive, |s| {
                s.cursor(CursorStyle::Crosshair)
                    .on_mouse_move(cx.listener(Self::inspect))
                    .on_hover(cx.listener(|desk, inside: &bool, _, cx| {
                        if !inside && desk.cursor.take().is_some() {
                            cx.notify();
                        }
                    }))
            })
            .child(plot.element(
                if interactive {
                    self.hit.clone()
                } else {
                    Default::default()
                },
                self.candles,
                if interactive {
                    self.cursor
                } else {
                    Some(n - 1)
                },
            ));
        col()
            .flex_1()
            .min_h_0()
            .child(div().flex().min_h_0().flex_1().child(canvas).child(axis))
            .child(dates)
    }

    fn stats(&self, plot: &Plot, offset: usize, compact: bool) -> Div {
        let current = &self.data.indicators[plot.start + offset];
        let observed = plot.bars().len() - 1;
        let period = if observed < RANGES[self.range] {
            format!("Range ({observed})")
        } else {
            "Range change".into()
        };
        let metrics = [
            (
                "SMA 20",
                current
                    .sma_20_paise
                    .map_or("—".into(), |v| format_inr(v.round() as i64)),
                MA,
            ),
            (
                "RSI 14",
                current.rsi_14.map_or("—".into(), |v| format!("{v:.2}")),
                INK,
            ),
            (&period, percent(plot.change), movement(plot.change)),
            ("Range high", format_inr(plot.high), INK),
            ("Range low", format_inr(plot.low), INK),
        ];
        row()
            .flex_none()
            .h(px(if compact { 56. } else { 66. }))
            .border_t_1()
            .border_color(rgb(EDGE))
            .children(metrics.map(|(title, value, color)| {
                col()
                    .gap_1()
                    .min_w_0()
                    .flex_1()
                    .child(label(title, 12., MUTED))
                    .child(number(value, if compact { 14. } else { 16. }, color).truncate())
            }))
    }

    fn empty(&self, cx: &Context<Self>) -> Div {
        let body = col().items_center().justify_center().flex_1().gap_3();
        if self.loading {
            return body.child(label("Reading workspace…", 14., MUTED));
        }
        if self.error.is_some() {
            return body
                .child(label("Could not load data", 20., INK))
                .child(button(
                    "retry",
                    "Reload workspace",
                    Action::Refresh,
                    Tone::Secondary,
                    cx,
                ));
        }
        if self.data.selected().is_some() {
            return body
                .child(label("No prices for this symbol", 20., INK))
                .child(label(
                    "Import its daily history to see the chart.",
                    13.,
                    MUTED,
                ));
        }
        if !self.view.query.is_empty() {
            return body
                .child(label("No matching instruments", 20., INK))
                .child(button(
                    "reset-query",
                    "Clear search",
                    Action::Clear,
                    Tone::Secondary,
                    cx,
                ));
        }
        if self.view.watched {
            return body
                .child(label("Your watchlist is empty", 20., INK))
                .child(label(
                    "Select a symbol and press Space to watch it.",
                    13.,
                    MUTED,
                ))
                .child(button(
                    "show-all",
                    "All symbols",
                    Action::Watch(false),
                    Tone::Secondary,
                    cx,
                ));
        }
        body.my_4()
            .border_1()
            .border_dashed()
            .rounded(px(8.))
            .border_color(rgb(EDGE))
            .child(label("Drop a price CSV here", 24., INK).font_family(SERIF))
            .child(label(
                "Daily NSE or BSE bars in rupees. Your data stays on this computer.",
                13.,
                MUTED,
            ))
            .child(number(artha_data::CSV_HEADER, 11., MUTED).py_2())
            .child(
                row()
                    .gap_2()
                    .child(button(
                        "choose",
                        "Open CSV",
                        Action::Open,
                        Tone::Primary,
                        cx,
                    ))
                    .child(button(
                        "explore",
                        "Explore synthetic demo",
                        Action::Switch,
                        Tone::Secondary,
                        cx,
                    )),
            )
    }

    fn detail(&self, compact: bool, cx: &Context<Self>) -> Div {
        let pane = col()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .px(px(if compact { 18. } else { 26. }))
            .pt(px(if compact { 14. } else { 22. }))
            .pb_2()
            .gap(px(if compact { 9. } else { 13. }));
        let Some(item) = self.data.selected() else {
            return pane.child(self.empty(cx));
        };
        let pane = pane.child(self.quote(item, compact, cx));
        let Some(plot) = Plot::new(&self.data, self.range) else {
            return pane.child(self.empty(cx));
        };
        let last = plot.bars().len() - 1;
        let offset = self.cursor.unwrap_or(last).min(last);
        let stats = self.stats(&plot, offset, compact);
        pane.child(self.chart_controls(cx))
            .child(self.inspection(&plot, offset, compact))
            .child(self.graph(plot, cx))
            .child(stats)
    }

    fn footer(&self) -> Div {
        let bar = row()
            .h(px(29.))
            .px_3()
            .gap_5()
            .flex_none()
            .border_t_1()
            .border_color(rgb(EDGE))
            .bg(rgb(PANEL));
        if let Some(error) = &self.error {
            return bar
                .child(label(error, 12., DOWN).flex_1().truncate())
                .child(label("Esc  Dismiss", 11., MUTED));
        }
        if let Some(pane) = &self.pane {
            let (label_text, keys) = match pane {
                #[cfg(feature = "upstox")]
                Pane::Quotes(_) => (
                    "Read only   /   INR   /   No streaming",
                    "Ctrl / Cmd + A   Select all      Ctrl / Cmd + V   Paste      Enter   Fetch once      Esc   Chart",
                ),
                Pane::Lab(lab) if lab.forward.is_some() => (
                    "Equities only  /  INR  /  No orders",
                    if lab.path.is_some() {
                        "Ctrl / Cmd + V   Paste path     Enter   Preview     Esc   Cancel"
                    } else if lab.editing.is_some() {
                        "Tab   Next field     Ctrl / Cmd + Enter   Run folds     Esc   Leave input"
                    } else {
                        "↑↓   Fold     ←→   Session     D   Ranks     T   Ledger     PgUp/Dn   Page     Ctrl + Enter   Run"
                    },
                ),
                Pane::Lab(lab) if lab.basket.is_some() => (
                    "Equities only  /  INR  /  No orders",
                    if lab.editing.is_some() {
                        "Tab   Next field     Enter   Apply     Esc   Leave input"
                    } else {
                        "↑↓   Stock    Space   Include    B   Benchmark    J/K   Rebalance    D   Ranks    P   End positions    T   Ledger"
                    },
                ),
                Pane::Lab(lab) if lab.form.spot.is_some() => (
                    "Spot only  /  UTC  /  No FX or orders",
                    if lab.editing.is_some() {
                        "Tab   Next input     Enter   Run     Esc   Leave input"
                    } else {
                        "↑↓   Strategy     ←→   Candle     T   Tape     Enter   Run     Esc   Crypto"
                    },
                ),
                Pane::Lab(lab) => (
                    "Simulation only  /  INR  /  No orders",
                    if lab.path.is_some() {
                        "Ctrl / Cmd + V   Paste path     Enter   Preview     Esc   Cancel"
                    } else if lab.library.is_some() {
                        "↑↓   Recipe     Tab   Ticker or dates     Ctrl / Cmd + Enter   Test     Esc   Back"
                    } else if lab.editing.is_some() {
                        "Tab   Next input     Enter   Run     Esc   Leave input"
                    } else {
                        "↑↓   Strategy     ←→   Session     PgUp/Dn   Page     T   Tape     Enter   Run     Esc   Desk"
                    },
                ),
                Pane::Ledger(_) => (
                    "Read only   /   INR   /   Not live",
                    "Tab   Change book      Enter   Read      ↑↓   Select      PgUp / PgDn   Page      Esc   Chart",
                ),
                Pane::Report(_) => (
                    "Chart only   /   No portfolio data",
                    "←→   Observation      Ctrl / Cmd + O   Choose path      Esc   Chart",
                ),
            };
            return bar
                .child(label(label_text, 12., MUTED).flex_1())
                .child(label(keys, 11., MUTED));
        }
        if self.presets.open {
            let status = if self.loading {
                "Reading workspace…"
            } else if self.presets.saved {
                "Saved chart view"
            } else if self.view.demo {
                "Demo views stay in memory"
            } else {
                "Local views are unencrypted"
            };
            return bar.child(label(status, 12., MUTED).flex_1()).child(label(
                "Tab   Change focus      ↑↓   Select      Enter   Save or open      Esc   Back",
                11.,
                MUTED,
            ));
        }
        if self.explorer.panel == Some(Panel::Crypto) {
            let keys = if self.explorer.field.is_some() {
                "YYYY-MM-DD or YYYY-MM-DDTHH:MM:SSZ     Tab   Field     Enter   Apply     Esc   Leave"
            } else if self.explorer.crypto.query.is_some() {
                "Type venue, pair or interval     ↑↓   Select     Enter   Choose     Esc   Cancel"
            } else {
                "Ctrl F   Filter    ↑↓   Pair    ←→   Candle    PgUp/Dn   Pan    G   Gap    C   Style    Esc   Desk"
            };
            return bar
                .child(label("Offline   /   UTC   /   Spot", 12., MUTED).flex_1())
                .child(label(keys, 11., MUTED));
        }
        if let Some(panel) = self.explorer.panel
            && matches!(panel, Panel::Movers | Panel::Calendar)
        {
            let keys = if self.explorer.field.is_some() || self.explorer.sheet.is_none() {
                "Tab   Edit      Enter   Apply      Esc   Back"
            } else if panel == Panel::Calendar {
                "W   Watchlist     ←→   Kind     ↑↓   Event     G   Chart     Tab   Edit dates     Esc   Back"
            } else {
                "←→   List     ↑↓   Ticker     G   Chart     Tab   Edit date     Esc   Back"
            };
            return bar
                .child(label("Read only   /   IST   /   Not live", 12., MUTED).flex_1())
                .child(label(keys, 11., MUTED));
        }
        if self.explorer.panel.is_some() {
            return bar.child(label("Read only   /   IST   /   Not live", 12., MUTED).flex_1())
                .child(label("Tab   Edit      Enter   Apply      ↑↓   Inspect      PgUp / PgDn   Page      Esc   Back", 11., MUTED));
        }
        if self.controls.reader.section != crate::desk::company::Section::Overview {
            let keys = if self.controls.reader.editing.is_some() {
                "YYYY-MM-DD   ·   Enter to apply   ·   Esc to cancel"
            } else if self.controls.reader.section == crate::desk::company::Section::Financials {
                "↑↓   Symbol      ←→   Period      I B C   Statement      Q A   Frequency      D   Cutoff      Esc   Desk"
            } else {
                "↑↓   Symbol      ←→   Headline      D   Cutoff      Esc   Desk"
            };
            return bar
                .child(label("Offline   /   IST   /   Read only", 12., MUTED).flex_1())
                .child(label(keys, 11., INK));
        }
        let status = if self.loading {
            "Reading workspace…"
        } else if self.picking {
            "Choose a CSV…"
        } else if let Some(notice) = &self.data.notice {
            notice
        } else if self.searching {
            "Type to search   ·   Esc to clear"
        } else {
            "Offline   /   INR   /   Daily"
        };
        bar.child(label(status, 12., MUTED).flex_1().truncate())
            .children(
                [
                    ("/", "Commands"),
                    ("↑↓", "Select"),
                    ("←→", "Inspect"),
                    ("Space", "Watch"),
                    ("1–4", "Range"),
                    ("P", "Compare"),
                    (
                        "X",
                        if self.controls.expanded {
                            "Desk"
                        } else {
                            "Expand"
                        },
                    ),
                ]
                .map(|(key, action)| {
                    row()
                        .gap_2()
                        .child(number(key, 11., INK))
                        .child(label(action, 11., QUIET))
                }),
            )
    }
}

impl Render for Desk {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let compact = viewport.width < px(1050.) || viewport.height < px(680.);
        let root = col()
            .size_full()
            .bg(rgb(BASE))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key));
        if let Some(screens) = &self.controls.screens {
            return root.child(self.screen_panel(
                screens,
                viewport.width.into(),
                viewport.height.into(),
                cx,
            ));
        }
        root.on_drop(cx.listener(Self::dropped))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_2().border_color(rgb(COPPER)))
            .relative()
            .child(self.header(viewport.width.into(), cx))
            .child(if let Some(pane) = &self.pane {
                self.workspace_pane(pane, viewport.width.into(), viewport.height.into(), cx)
            } else if let Some(panel) = self.explorer.panel {
                if panel == Panel::Crypto {
                    self.crypto_panel(viewport.width.into(), viewport.height.into(), cx)
                } else if matches!(panel, Panel::Movers | Panel::Calendar) {
                    self.board(panel, viewport.width.into(), viewport.height.into(), cx)
                } else {
                    self.research_panel(panel, compact, viewport.height.into(), cx)
                }
            } else if !self.presets.open && !self.controls.expanded {
                self.research_desk(viewport.width.into(), viewport.height.into(), cx)
            } else {
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.sidebar(compact, viewport.height.into(), cx))
                    .child(self.detail(compact, cx))
            })
            .child(self.footer())
            .when_some(self.controls.palette.as_ref(), |s, menu| {
                s.child(self.launcher(menu, cx))
            })
            .when_some(self.price_path.as_ref(), |s, prompt| {
                s.child(self.price_dialog(prompt, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_preserves_missing_values_and_indian_digit_groups() {
        assert_eq!(percent(None), "—");
        assert_eq!(percent(Some(-0.5)), "-0.50%");
        assert_eq!(volume(0), "0");
        assert_eq!(volume(901), "901");
        assert_eq!(volume(12345678), "1,23,45,678");
        assert_eq!(date("2025-01-06", true), "06 Jan 2025");
    }
}
