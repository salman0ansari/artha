mod plot;
use super::*;
use crate::desk::crypto::atoms;
use crate::{
    desk::crypto::{Collection, Command as SpotCommand, PAGE as MARKET_PAGE, SPANS},
    research::Field,
};
use artha_crypto::{Candle, Decimal, Series};

fn control(
    id: &'static str,
    title: &'static str,
    cmd: SpotCommand,
    active: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    tiny(id, title, Action::Crypto(cmd), active, cx)
}

fn explains(title: &str, text: &str) -> Div {
    col()
        .p_4()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(label(title, 15., INK).font_weight(FontWeight::SEMIBOLD))
        .child(
            div()
                .text_size(px(13.))
                .text_color(rgb(MUTED))
                .line_height(px(20.))
                .child(text.to_owned()),
        )
}

fn metric(name: &str, text: String, ink: u32) -> Div {
    row()
        .gap_2()
        .h(px(25.))
        .flex_none()
        .child(caption(name))
        .child(spacer())
        .child(number(text, 12., ink).truncate())
}

fn price_move(c: &Candle) -> (String, u32) {
    let a = c.open.atoms();
    let b = c.close.atoms();
    let sign = if b > a {
        "+"
    } else if b < a {
        "−"
    } else {
        ""
    };
    (
        format!("{sign}{}", atoms(a.abs_diff(b))),
        if b > a {
            UP
        } else if b < a {
            DOWN
        } else {
            MUTED
        },
    )
}

impl Desk {
    pub(in crate::ui) fn crypto_panel(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let form = self.explorer.form();
        let path = form.path.as_deref().and_then(|p| p.file_name());
        let title = row()
            .h(px(43.))
            .flex_none()
            .px_3()
            .gap_3()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(label("Crypto spot", 15., INK).font_weight(FontWeight::SEMIBOLD))
            .child(rule())
            .child(caption("Historical candles   /   UTC   /   No live feed"))
            .child(spacer())
            .when(self.view.demo, |s| {
                s.child(caption("Synthetic  ·  BTC and ETH examples"))
            })
            .when(!self.view.demo, |s| {
                s.when_some(path, |s, n| {
                    s.child(caption(n.to_string_lossy()).max_w(px(200.)))
                })
                .child(tiny("crypto-choose", "Crypto CSV", Action::Open, false, cx))
                .when(path.is_some(), |s| {
                    s.child(tiny("crypto-unlink", "Unlink", Action::Forget, false, cx))
                })
            });
        let dates = row()
            .h(px(40.))
            .px_3()
            .gap_3()
            .flex_none()
            .bg(rgb(STRIP))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(self.board_field(Field::FromUtc, cx))
            .child(self.board_field(Field::ThroughUtc, cx))
            .child(tiny(
                "crypto-load",
                "Apply",
                Action::Refresh,
                self.explorer.field.is_some(),
                cx,
            ))
            .child(control(
                "crypto-clear",
                "All dates",
                SpotCommand::AllDates,
                false,
                cx,
            ))
            .child(spacer())
            .child(caption("Inclusive candle starts"))
            .when_some(self.explorer.series(), |s, series| {
                if series.interval == "1d" {
                    s.child(button(
                        "spot-replay",
                        "Replay   R",
                        Action::Crypto(SpotCommand::Replay),
                        Tone::Secondary,
                        cx,
                    ))
                } else {
                    s.child(caption("Replay needs 1d"))
                }
            });
        let shell = col().flex_1().min_h_0().min_w_0().child(title).child(dates);
        let Some(spot) = self.explorer.spot() else {
            let body = if let Some(err) = &self.error {
                explains("Cannot read these candles", err)
            } else if self.loading {
                explains("Reading local data…", "Checking each market and interval.")
            } else if !self.view.demo && form.path.is_none() {
                explains(
                    "Link a historical spot CSV",
                    "Choose Crypto CSV or drop a normalized file you are authorized to use. Venue, BASE/QUOTE, UTC interval, exact OHLC prices and base volume are required. This view does not import stock prices, connect to an exchange or place orders.",
                )
            } else {
                explains(
                    "Set the UTC window",
                    "Use YYYY-MM-DD or YYYY-MM-DDTHH:MM:SSZ. Empty bounds include all observed candles. Press Enter to apply.",
                )
            };
            return shell.child(body);
        };
        let left = (width * 0.245).clamp(287., 380.);
        let pair = self.explorer.series();
        let mut aside = col()
            .id("spot-left")
            .w(px(left))
            .flex_none()
            .min_h_0()
            .overflow_y_scroll()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(self.crypto_pairs(spot, cx));
        let content = if let Some(series) = pair {
            aside = aside.child(self.crypto_facts(series, cx));
            self.crypto_main(series, width - left, height, cx)
        } else if let Some(m) = self
            .explorer
            .crypto
            .active
            .and_then(|i| spot.markets.get(i))
        {
            explains(
                &m.key,
                m.data
                    .as_ref()
                    .err()
                    .map_or("No observations", String::as_str),
            )
        } else {
            explains(
                "Series is no longer in this file",
                "Choose another exact venue, base, quote and interval. A similarly named series is never substituted.",
            )
        };
        shell.child(div().flex().flex_1().min_h_0().child(aside).child(content))
    }

    fn crypto_pairs(&self, data: &Collection, cx: &Context<Self>) -> Div {
        let state = &self.explorer.crypto;
        let query = state.query.as_deref();
        let matches = data.matches(query);
        let at = if query.is_some() {
            state.candidate
        } else {
            state.active.unwrap_or(0)
        };
        let start = at / MARKET_PAGE * MARKET_PAGE;
        let end = (start + MARKET_PAGE).min(matches.len());
        let title = strip("Spot markets")
            .child(caption(data.markets.len().to_string()))
            .child(spacer())
            .child(control(
                "spot-find",
                "Filter  Ctrl F",
                SpotCommand::Filter,
                query.is_some(),
                cx,
            ));
        let mut body = col()
            .flex_none()
            .child(title)
            .when_some(query, |s, text| {
                s.child(
                    row()
                        .px_3()
                        .h(px(31.))
                        .gap_1()
                        .bg(rgb(BASE))
                        .child(
                            number(
                                if text.is_empty() {
                                    "Venue, pair or interval"
                                } else {
                                    text
                                },
                                12.,
                                if text.is_empty() { QUIET } else { COPPER },
                            )
                            .truncate(),
                        )
                        .child(div().w(px(1.)).h(px(14.)).bg(rgb(COPPER))),
                )
            })
            .child(
                row()
                    .px_3()
                    .h(px(26.))
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(GRID))
                    .child(caption("VENUE / PAIR"))
                    .child(spacer())
                    .child(caption("LAST CLOSE")),
            );
        if matches.is_empty() {
            return body.child(caption("No matches. Esc to cancel.").p_3());
        }
        for (slot, &index) in matches.iter().enumerate().take(end).skip(start) {
            let m = &data.markets[index];
            let selected = if query.is_some() {
                slot == state.candidate
            } else {
                Some(index) == state.active
            };
            let bar = m.data.as_ref().ok().and_then(|s| s.bars.last());
            let ink = bar.map_or(QUIET, |b| price_move(b).1);
            let line =
                col()
                    .id(("crypto-key", index))
                    .h(px(55.))
                    .justify_center()
                    .gap_1()
                    .px_3()
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(GRID))
                    .cursor_pointer()
                    .when(selected, |s| s.bg(rgb(FOCUS)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.crypto_command(SpotCommand::Select(index), cx)
                    }))
                    .child(
                        row()
                            .gap_2()
                            .child(
                                label(&m.pair, 14., if selected { COPPER } else { INK })
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate(),
                            )
                            .child(number(&m.interval, 11., BLUE))
                            .child(spacer())
                            .child(
                                number(
                                    bar.map_or_else(|| "—".into(), |b| b.close.to_string()),
                                    12.,
                                    ink,
                                )
                                .truncate(),
                            ),
                    )
                    .child(
                        row()
                            .gap_2()
                            .child(caption(&m.venue))
                            .child(spacer())
                            .child(caption(bar.map_or("No observations", |b| &b.start_utc))),
                    );
            body = body.child(line);
        }
        body.child(
            row()
                .h(px(30.))
                .px_3()
                .gap_1()
                .child(caption(format!("{}–{end} of {}", start + 1, matches.len())))
                .child(spacer())
                .when(start > 0, |s| {
                    s.child(control(
                        "spot-prev",
                        "←",
                        SpotCommand::Select(matches[start - MARKET_PAGE]),
                        false,
                        cx,
                    ))
                })
                .when(end < matches.len(), |s| {
                    s.child(control(
                        "spot-next",
                        "→",
                        SpotCommand::Select(matches[end]),
                        false,
                        cx,
                    ))
                }),
        )
    }

    fn crypto_facts(&self, series: &Series, cx: &Context<Self>) -> Div {
        let first = &series.bars[0];
        let last = &series.bars[series.bars.len() - 1];
        let view = &self.explorer.crypto;
        let bar = &series.bars[view.hover.unwrap_or(view.cursor)];
        let (delta, ink) = price_move(bar);
        let missing = series.missing_intervals;
        let gap_color = if missing > 0 { COPPER } else { MUTED };
        col()
            .flex_none()
            .child(strip("Candle detail").child(spacer()).child(number(
                &series.interval,
                11.,
                BLUE,
            )))
            .child(
                col()
                    .px_3()
                    .py_2()
                    .child(metric("Start UTC", bar.start_utc.clone(), COPPER))
                    .child(metric("Open", bar.open.to_string(), INK))
                    .child(metric("High", bar.high.to_string(), INK))
                    .child(metric("Low", bar.low.to_string(), INK))
                    .child(metric("Close", bar.close.to_string(), ink))
                    .child(metric(
                        &format!("Close − open  /  {}", series.quote),
                        delta,
                        ink,
                    ))
                    .child(metric(
                        &format!("Volume  /  {}", series.base),
                        bar.volume.to_string(),
                        INK,
                    ))
                    .when(bar.missing_before > 0, |s| {
                        s.child(metric(
                            "Missing before",
                            bar.missing_before.to_string(),
                            COPPER,
                        ))
                    }),
            )
            .child(
                strip("Source coverage")
                    .child(spacer())
                    .when(missing > 0, |s| {
                        s.child(control(
                            "spot-gap",
                            "Next gap  G",
                            SpotCommand::NextGap,
                            false,
                            cx,
                        ))
                    }),
            )
            .child(
                col()
                    .px_3()
                    .py_2()
                    .child(metric("Observed", series.bars.len().to_string(), INK))
                    .child(metric("Missing intervals", missing.to_string(), gap_color))
                    .child(metric("First UTC", first.start_utc.clone(), MUTED))
                    .child(metric("Last UTC", last.start_utc.clone(), MUTED))
                    .child(metric("Source", series.source.clone(), MUTED)),
            )
    }

    fn crypto_main(&self, s: &Series, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let view = &self.explorer.crypto;
        let interval = view.range(s.bars.len());
        let ix = view.hover.unwrap_or(view.cursor);
        let selected = &s.bars[ix];
        let heading = row()
            .h(px(45.))
            .px_3()
            .gap_2()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(number(&s.venue, 12., COPPER).truncate())
            .child(
                label(&s.pair, 17., INK)
                    .font_weight(FontWeight::BOLD)
                    .truncate(),
            )
            .child(number(&s.interval, 12., BLUE))
            .child(rule())
            .child(number(selected.close.to_string(), 17., price_move(selected).1).truncate())
            .child(label(&s.quote, 12., MUTED).truncate())
            .child(spacer())
            .child(number(&selected.start_utc, 12., COPPER).truncate());
        let tools = row()
            .h(px(34.))
            .px_3()
            .gap_1()
            .flex_none()
            .bg(rgb(STRIP))
            .child(caption("Candles"))
            .children(
                ["20", "60", "120", "240"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, n)| control(n, n, SpotCommand::Zoom(i), view.span == SPANS[i], cx)),
            )
            .child(rule())
            .child(control(
                "spot-candles",
                "OHLC",
                SpotCommand::Style(false),
                !view.line,
                cx,
            ))
            .child(control(
                "spot-line",
                "Line",
                SpotCommand::Style(true),
                view.line,
                cx,
            ))
            .child(spacer())
            .when(interval.start > 0, |s| {
                s.child(control(
                    "spot-older",
                    "← Older",
                    SpotCommand::Pan(true),
                    false,
                    cx,
                ))
            })
            .child(caption(format!(
                "{}–{} of {}",
                interval.start + 1,
                interval.end,
                s.bars.len()
            )))
            .when(interval.end < s.bars.len(), |s| {
                s.child(control(
                    "spot-newer",
                    "Newer →",
                    SpotCommand::Pan(false),
                    false,
                    cx,
                ))
            });
        let units = row()
            .px_3()
            .gap_2()
            .h(px(28.))
            .flex_none()
            .child(caption(format!("Price in {} per {}", s.quote, s.base)))
            .child(rule())
            .child(caption(format!("Volume in {}", s.base)))
            .child(spacer())
            .when(s.missing_intervals > 0, |s| {
                s.child(label("Amber break = missing intervals", 11., COPPER))
            });
        col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(heading)
            .child(tools)
            .child(units)
            .child(self.crypto_plot(s, width - 24., cx))
            .child(self.crypto_tape(s, width, height, cx))
    }

    fn crypto_tape(&self, s: &Series, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let view = &self.explorer.crypto;
        let count = ((height - 507.) / 37.).floor().clamp(3., 9.) as usize;
        let at = view.hover.unwrap_or(view.cursor);
        let end = (at + 1 + count / 2).clamp(count.min(s.bars.len()), s.bars.len());
        let start = end.saturating_sub(count);
        let compact = width < 760.;
        let fields = if compact {
            vec!["OPEN", "CLOSE", "VOLUME"]
        } else {
            vec!["OPEN", "HIGH", "LOW", "CLOSE", "VOLUME"]
        };
        let title = strip("Observed candles")
            .child(caption("Newest first"))
            .child(spacer())
            .child(caption("UTC start   /   Quote units   /   Base volume"));
        let header = row()
            .h(px(25.))
            .px_3()
            .gap_2()
            .bg(rgb(PANEL))
            .child(caption("START  /  UTC").w(px(154.)).flex_none())
            .children(
                fields
                    .iter()
                    .map(|&f| caption(f).flex_1().min_w_0().text_right()),
            )
            .child(caption("GAP").w(px(59.)).text_right());
        let lines = (start..end).rev().map(|i| {
            let b = &s.bars[i];
            let vals = [b.open, b.high, b.low, b.close, b.volume];
            let mut line = row()
                .id(("crypto-bar", i))
                .h(px(if height < 735. { 24. } else { 28. }))
                .flex_none()
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(rgb(GRID))
                .when(i == at, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .on_click(
                    cx.listener(move |d, _, _, cx| d.crypto_command(SpotCommand::Candle(i), cx)),
                )
                .child(
                    number(&b.start_utc, 12., if i == at { COPPER } else { MUTED })
                        .w(px(154.))
                        .flex_none(),
                );
            for (field, v) in vals.into_iter().enumerate() {
                if compact && (field == 1 || field == 2) {
                    continue;
                }
                line = line.child(cell(
                    v.to_string(),
                    if field == 3 { price_move(b).1 } else { INK },
                ));
            }
            let gap = b.missing_before;
            line.child(
                number(
                    if gap > 0 {
                        gap.to_string()
                    } else {
                        "—".into()
                    },
                    11.,
                    if gap > 0 { COPPER } else { QUIET },
                )
                .w(px(59.))
                .truncate()
                .text_right(),
            )
        });
        col().flex_none().child(title).child(header).children(lines)
    }
}
