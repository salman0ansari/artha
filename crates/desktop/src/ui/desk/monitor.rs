use super::*;
use crate::Edit;

impl Desk {
    pub(super) fn monitor(&self, short: bool, cx: &Context<Self>) -> Div {
        let start = self.data.at / PAGE * PAGE;
        let n = self.data.matched;
        let filter = self.searching || !self.view.query.is_empty();
        let header = strip("Monitor")
            .child(spacer())
            .child(tiny(
                "mon-all",
                "All",
                Action::Watch(false),
                !self.view.watched,
                cx,
            ))
            .child(tiny(
                "mon-watch",
                "Watchlist",
                Action::Watch(true),
                self.view.watched,
                cx,
            ))
            .child(tiny("mon-filter", "Filter", Action::Search, filter, cx));
        let cols = row()
            .h(px(24.))
            .px_3()
            .gap_1()
            .child(caption("SYMBOL").flex_1())
            .child(caption("TREND").w(px(54.)).text_center())
            .child(caption("CLOSE").w(px(62.)).text_right())
            .child(caption("CHG %").w(px(62.)).text_right());
        let rows = self.data.page.iter().enumerate().map(|(i, r)| {
            let index = start + i;
            let active = index == self.data.at;
            let color = movement(r.change);
            let (ex, name) = r.symbol.split_once(':').unwrap_or(("", &r.symbol));
            row()
                .id(("mon-row", index))
                .h(px(if short { 26. } else { 32. }))
                .gap_1()
                .pr_3()
                .pl(px(10.))
                .border_l_2()
                .border_t_1()
                .border_color(rgb(GRID))
                .when(active, |s| s.bg(rgb(FOCUS)).border_color(rgb(FOCUS)))
                .when(!active, |s| s.hover(|s| s.bg(rgb(HOVER))))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Select(index), cx)))
                .child(
                    row()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            label(name, 12., if active { COPPER } else { INK })
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate(),
                        )
                        .when(ex == "BSE", |s| s.child(number("B", 10., BLUE)))
                        .when(r.watched, |s| s.child(label("★", 11., COPPER))),
                )
                .child(chart::sparkline(r.trend.clone(), color))
                .child(
                    number(r.close.map_or("—".into(), format_inr), 12., INK)
                        .w(px(62.))
                        .text_right()
                        .truncate(),
                )
                .child(
                    number(percent(r.change), 12., color)
                        .w(px(62.))
                        .text_right()
                        .truncate(),
                )
        });
        let mut card = col()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(header)
            .when(filter, |s| s.child(self.search(cx).my_1()))
            .child(cols)
            .children(rows);
        if n == 0 {
            card = card.child(
                label(
                    if self.view.watched {
                        "No watched symbols"
                    } else {
                        "No matching symbols"
                    },
                    12.,
                    MUTED,
                )
                .p_3(),
            );
        }
        card.child(
            row()
                .px_3()
                .h(px(29.))
                .gap_1()
                .border_t_1()
                .border_color(rgb(GRID))
                .child(caption(format!(
                    "{}–{} of {n}",
                    (start + 1).min(n),
                    (start + PAGE).min(n)
                )))
                .child(spacer())
                .when(n > PAGE, |s| {
                    s.when(start > 0, |s| {
                        s.child(tiny(
                            "mon-prev",
                            "←",
                            Action::Select(start.saturating_sub(PAGE)),
                            false,
                            cx,
                        ))
                    })
                    .when(start + PAGE < n, |s| {
                        s.child(tiny(
                            "mon-next",
                            "→",
                            Action::Select(start + PAGE),
                            false,
                            cx,
                        ))
                    })
                })
                .when(n <= PAGE, |s| s.child(caption("Last two closes"))),
        )
    }

    pub(super) fn returns(&self, short: bool, cx: &Context<Self>) -> Div {
        let cols = row()
            .h(px(24.))
            .gap_1()
            .px_3()
            .child(caption("TICKER").w(px(65.)))
            .children([1, 5, 20, 60].map(|n| caption(format!("{n}S")).flex_1().text_right()));
        let peer = self.data.comparison().map(|(s, _)| s);
        let rows = self.data.page.iter().enumerate().map(|(index, r)| {
            let primary = Some(&r.symbol) == self.data.selected().map(|r| &r.symbol);
            let compared = Some(r.symbol.as_str()) == peer;
            let bar = row()
                .id(("return-row", index))
                .h(px(if short { 23. } else { 28. }))
                .gap(px(2.))
                .px_2()
                .child(
                    label(
                        key(&r.symbol),
                        12.,
                        if primary {
                            COPPER
                        } else if compared {
                            BLUE
                        } else {
                            INK
                        },
                    )
                    .w(px(66.))
                    .pl_1()
                    .truncate(),
                )
                .children([1, 5, 20, 60].map(|n| {
                    let value = period(&r.closes, &self.data.bars, n);
                    let tint = match value {
                        Some(v) if v >= 3. => 0x12443d,
                        Some(v) if v > 0. => 0x112e2d,
                        Some(v) if v <= -3. => 0x47232d,
                        Some(v) if v < 0. => 0x301f29,
                        _ => BASE,
                    };
                    let text = value.map_or_else(|| "—".into(), |p| format!("{p:+.2}"));
                    cell(text, movement(value)).px_1().py(px(2.)).bg(rgb(tint))
                }));
            if primary || r.closes.is_empty() {
                bar
            } else {
                let symbol = r.symbol.clone();
                bar.cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if !d.loading {
                            d.controls.reader.open(Section::Overview);
                            d.view.peer = Some(symbol.clone());
                            d.load(Edit::Browse, cx);
                        }
                    }))
            }
        });
        col()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .pb_1()
            .child(
                strip("Returns  %")
                    .child(spacer())
                    .child(caption("Click a peer to compare")),
            )
            .child(cols)
            .children(rows)
            .child(
                caption("Same dates  ·  S = observed sessions")
                    .mt_1()
                    .px_3(),
            )
    }

    pub(super) fn history_tape(&self, height: f32, cx: &Context<Self>) -> Div {
        let bars = &self.data.bars;
        let n = (RANGES[self.range] + 1).min(bars.len());
        let last = self.cursor.unwrap_or(n - 1).min(n - 1);
        let max = if height < 785. { 9 } else { 15 };
        let from = last.saturating_add(3).max(max).min(n);
        let peak = bars[bars.len() - n..]
            .iter()
            .map(|b| b.volume)
            .max()
            .unwrap_or(1)
            .max(1);
        let rows = (from.saturating_sub(max)..from).rev().map(|i| {
            let index = bars.len() - n + i;
            let bar = &bars[index];
            let change = self.data.indicators[index].return_1_pct;
            let active = i == last;
            let v = (bar.volume as f64 / peak as f64) as f32;
            row()
                .id(("session-row", index))
                .flex_none()
                .h(px(if height < 785. { 23. } else { 26. }))
                .px_3()
                .gap_1()
                .border_t_1()
                .border_color(rgb(GRID))
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.cursor = Some(i);
                    cx.notify();
                }))
                .child(
                    number(
                        date(&bar.date, false),
                        11.,
                        if active { COPPER } else { MUTED },
                    )
                    .w(px(53.)),
                )
                .child(cell(format_inr(bar.close_paise), INK))
                .child(cell(percent(change), movement(change)))
                .child(
                    row()
                        .relative()
                        .w(px(74.))
                        .h(px(19.))
                        .child(
                            div()
                                .absolute()
                                .right_0()
                                .w(relative(v))
                                .h_full()
                                .bg(rgb(if active { 0x284967 } else { 0x192b3e })),
                        )
                        .child(
                            number(volume(bar.volume), 11., INK)
                                .relative()
                                .w_full()
                                .text_right()
                                .pr_1()
                                .truncate(),
                        ),
                )
        });
        let header = row()
            .h(px(25.))
            .px_3()
            .gap_1()
            .flex_none()
            .child(caption("DATE").w(px(53.)))
            .child(caption("CLOSE").flex_1().text_right())
            .child(caption("CHG %").flex_1().text_right())
            .child(caption("VOLUME").w(px(74.)).text_right());
        let year = &bars[bars.len() - n + last].date[..4];
        col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(
                strip("Daily history")
                    .child(spacer())
                    .child(number(year, 11., MUTED)),
            )
            .child(header)
            .child(
                col()
                    .id("history-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
    }
}
