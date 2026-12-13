//! A single linked workspace. The price cursor and stock selection drive
//! every price panel; filings / events have their own explicit cutoffs.
mod board;
mod charting;
mod company;
mod crypto;
mod inspector;
mod lab;
mod launcher;
mod monitor;
mod screens;

use super::*;
use crate::desk::company::{Command, Section};
use crate::desk::{Comparison, Excerpt, Palette, Pick, period};

const STRIP: u32 = 0x162230;
const HOVER: u32 = 0x1d3042;
const FOCUS: u32 = 0x1a3043;
const BLUE: u32 = 0x6cbbff;
const LILAC: u32 = 0xbca7ff;

fn strip(title: &str) -> Div {
    row()
        .flex_none()
        .h(px(32.))
        .px_3()
        .gap_2()
        .bg(rgb(STRIP))
        .border_b_1()
        .border_color(rgb(EDGE))
        .child(label(title, 12., INK).font_weight(FontWeight::SEMIBOLD))
}

fn spacer() -> Div {
    div().min_w_0().flex_1()
}

fn caption(text: impl Into<String>) -> Div {
    label(text, 11., QUIET).truncate()
}

fn cell(value: impl Into<String>, color: u32) -> Div {
    number(value, 12., color)
        .flex_1()
        .min_w_0()
        .text_right()
        .truncate()
}

fn key(symbol: &str) -> &str {
    symbol.split_once(':').map_or(symbol, |(_, ticker)| ticker)
}

fn tiny(
    id: &'static str,
    title: &'static str,
    action: Action,
    active: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    row()
        .id(id)
        .h(px(23.))
        .px(px(7.))
        .flex_none()
        .text_size(px(12.))
        .whitespace_nowrap()
        .text_color(rgb(if active { COPPER } else { MUTED }))
        .when(active, |s| {
            s.bg(rgb(TINT)).border_b_1().border_color(rgb(COPPER))
        })
        .hover(|s| s.bg(rgb(HOVER)).text_color(rgb(INK)))
        .cursor_pointer()
        .on_click(cx.listener(move |desk, _, _, cx| desk.action(action, cx)))
        .child(title)
}

fn mini_amount(value: Option<i64>) -> String {
    value.map_or_else(
        || "—".to_owned(),
        |v| {
            let rupees = v as f64 / 100.;
            if rupees.abs() >= 10_000_000. {
                format!("{:.2} Cr", rupees / 10_000_000.)
            } else if rupees.abs() >= 100_000. {
                format!("{:.2} L", rupees / 100_000.)
            } else {
                format_inr(v)
            }
        },
    )
}

impl Desk {
    pub(super) fn research_desk(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let wide = width >= 1120.;
        let left = (width * 0.238).clamp(278., 356.);
        let right = (width * 0.225).clamp(274., 352.);
        let short = height < 785.;
        let mut body = col().flex_1().min_h_0().overflow_hidden();
        let mut panes = div().flex().flex_1().min_h_0();
        let has_data = !self.data.bars.is_empty();
        if let Some(item) = self.data.selected() {
            body = body.child(self.instrument_bar(item, width, cx));
        }
        let left_pane = col()
            .w(px(left))
            .flex_none()
            .min_h_0()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(self.monitor(short, cx))
            .when(has_data, |s| s.child(self.returns(short, cx)))
            .when(has_data, |s| s.child(self.history_tape(height, cx)));
        panes = panes.child(left_pane);
        let Some(plot) = Plot::new(&self.data, self.range) else {
            return body.child(panes.child(self.empty(cx)));
        };
        if self.controls.reader.section != Section::Overview {
            return body.child(panes.child(self.company_pane(width - left, height, cx)));
        }
        let offset = self
            .cursor
            .unwrap_or(plot.bars().len() - 1)
            .min(plot.bars().len() - 1);
        let center_width = width - left - if wide { right } else { 0. };
        let chart = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.price_pane(&plot, offset, center_width, cx))
            .child(self.comparison_pane(&plot, offset, center_width, height, cx));
        panes = panes.child(chart);
        if wide {
            panes = panes.child(self.inspector(&plot, offset, short, right, cx));
        }
        body.child(panes)
    }

    fn quote_source(&self, cx: &Context<Self>) -> String {
        if self.view.demo {
            return "Not live".into();
        }
        if self.data.sources.is_empty() {
            return "No source".into();
        }

        // Keep an overlong attribution visibly abbreviated, not clipped.
        let source = self.data.sources.join(", ");
        let style = gpui::TextStyle::default();
        let mut runs = vec![style.to_run(source.len())];
        cx.text_system()
            .line_wrapper(style.font(), px(12.))
            .truncate_line(source.into(), px(180.), "…", &mut runs)
            .to_string()
    }

    fn instrument_bar(&self, item: &Row, width: f32, cx: &Context<Self>) -> Div {
        let (exchange, ticker) = item.symbol.split_once(':').unwrap_or(("", &item.symbol));
        let bars = &self.data.bars;
        let change = bars
            .last_chunk::<2>()
            .map(|[a, b]| b.close_paise - a.close_paise);
        let ink = movement(item.change);
        let gap = px(if width < 1120. { 8. } else { 12. });
        // Reserve the controls first. Only wrap between complete quote fields:
        // squeezing independent text nodes can cut through digits and dates.
        let mut details = row()
            .flex_1()
            .min_w_0()
            .min_h(px(45.))
            .py(px(4.))
            .flex_wrap()
            .gap_x(gap)
            .child(
                row()
                    .flex_none()
                    .gap(gap)
                    .child(number(exchange, 12., COPPER).font_weight(FontWeight::BOLD))
                    .child(label(ticker, 18., INK).font_weight(FontWeight::BOLD)),
            );
        if let Some(last) = bars.last() {
            let delta = change.map_or_else(
                || "—".to_owned(),
                |v| format!("{}{}", if v > 0 { "+" } else { "" }, format_inr(v)),
            );
            let source = self.quote_source(cx);
            details = details
                .child(
                    row().flex_none().gap(gap).child(rule()).child(
                        number(format!("₹{}", format_inr(last.close_paise)), 19., INK)
                            .font_weight(FontWeight::SEMIBOLD),
                    ),
                )
                .child(number(format!("{delta}  {}", percent(item.change)), 13., ink).flex_none())
                .child(
                    row()
                        .flex_none()
                        .gap(gap)
                        .items_start()
                        .child(rule())
                        .child(label(
                            format!("Close  {}", date(&last.date, true)),
                            12.,
                            MUTED,
                        ))
                        .child(label(source, 12., QUIET)),
                );
        }
        row()
            .flex_none()
            .px_3()
            .gap(gap)
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(details)
            .child(tiny(
                "desk-watch",
                if item.watched {
                    "★ Watching"
                } else {
                    "☆ Watch"
                },
                Action::Toggle,
                item.watched,
                cx,
            ))
            .when(width > 1080., |s| {
                s.child(tiny("desk-saved", "Saved", Action::Presets, false, cx))
            })
            .child(rule())
            .when(!bars.is_empty(), |s| {
                s.children(
                    [
                        ("desk-overview", "Chart", Section::Overview),
                        ("desk-financials", "Financials", Section::Financials),
                        ("desk-news", "News", Section::News),
                    ]
                    .map(|(id, title, mode)| {
                        tiny(
                            id,
                            title,
                            Action::Company(Command::Section(mode)),
                            self.controls.reader.section == mode,
                            cx,
                        )
                    }),
                )
            })
            .child(tiny(
                "desk-filings",
                "Filings",
                Action::Panel(Some(Panel::Filings)),
                false,
                cx,
            ))
            .child(tiny(
                "desk-calendar",
                "Calendar",
                Action::Panel(Some(Panel::Calendar)),
                false,
                cx,
            ))
            .when(width >= 1030., |s| {
                s.child(tiny(
                    "desk-options",
                    "Options",
                    Action::Panel(Some(Panel::Options)),
                    false,
                    cx,
                ))
            })
            .when(!bars.is_empty() && width >= 1030., |s| {
                s.child(tiny("desk-report", "Report", Action::Report, false, cx))
            })
    }
}
