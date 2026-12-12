use super::*;
use artha_overview::{Breadth, Sector};

fn coverage(b: &Breadth, height: f32) -> Div {
    let total = b.total.max(1) as f32;
    row()
        .h(px(height))
        .w_full()
        .flex_none()
        .bg(rgb(EDGE))
        .children(
            [(b.advanced, UP), (b.unchanged, MUTED), (b.declined, DOWN)]
                .into_iter()
                .map(|(n, ink)| div().h_full().w(relative(n as f32 / total)).bg(rgb(ink))),
        )
}

fn sector_tint(value: Option<f64>) -> u32 {
    match value {
        None => PANEL,
        Some(n) if n >= 2. => 0x125443,
        Some(n) if n >= 1. => 0x154438,
        Some(n) if n >= 0.5 => 0x15372f,
        Some(n) if n > 0. => 0x142c29,
        Some(n) if n <= -2. => 0x652a35,
        Some(n) if n <= -1. => 0x522632,
        Some(n) if n <= -0.5 => 0x40242d,
        Some(n) if n < 0. => 0x302027,
        Some(_) => STRIP,
    }
}

fn sector_cell(cell: &Sector, short: bool) -> Div {
    let b = &cell.breadth;
    let mean = b.equal_weight_return_pct;
    col()
        .flex_1()
        .min_w_0()
        .h(px(if short { 84. } else { 100. }))
        .px_3()
        .py_2()
        .justify_between()
        .bg(rgb(sector_tint(mean)))
        .child(
            row()
                .gap_2()
                .child(
                    label(&cell.sector, 14., INK)
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .child(spacer())
                .child(number(percent(mean), 15., movement(mean)).flex_none()),
        )
        .child(
            row()
                .gap_2()
                .child(number(format!("{} up", b.advanced), 11., UP))
                .child(number(format!("{} flat", b.unchanged), 11., MUTED))
                .child(number(format!("{} down", b.declined), 11., DOWN))
                .child(spacer())
                .child(number(format!("{}/{}", b.compared(), b.total), 11., INK).truncate()),
        )
        .child(coverage(b, 3.))
}

fn header(left: &str, right: &str, min_width: f32) -> Div {
    row()
        .flex_none()
        .h(px(25.))
        .px_3()
        .gap_2()
        .bg(rgb(PANEL))
        .child(caption("#").w(px(21.)))
        .child(caption("SYMBOL").min_w_0().flex_1())
        .when(min_width >= 590., |s| {
            s.child(caption("SECTOR").min_w_0().flex_1())
        })
        .when(min_width >= 395., |s| {
            s.child(caption("TREND").w(px(54.)).text_center())
        })
        .when(min_width >= 460., |s| {
            s.child(caption("CLOSE").w(px(78.)).text_right())
        })
        .child(caption(left).w(px(84.)).text_right())
        .child(caption(right).w(px(71.)).text_right())
}

impl Desk {
    pub(super) fn market_board(
        &self,
        market: &Market,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let report = &market.report;
        let b = &report.breadth;
        let prior = report
            .previous_session
            .as_deref()
            .map_or_else(|| "No prior session".to_owned(), |s| date(s, true));
        let summary = row()
            .px_3()
            .h(px(43.))
            .flex_none()
            .gap_3()
            .child(label("Market breadth", 14., INK).font_weight(FontWeight::SEMIBOLD))
            .child(
                number(
                    format!("{}  →  {}", prior, date(&report.as_of, true)),
                    12.,
                    MUTED,
                )
                .truncate(),
            )
            .child(spacer())
            .child(caption("Compared"))
            .child(number(format!("{}/{}", b.compared(), b.total), 12., INK))
            .child(rule())
            .child(number(format!("{} up", b.advanced), 12., UP))
            .child(number(format!("{} flat", b.unchanged), 12., MUTED))
            .child(number(format!("{} down", b.declined), 12., DOWN))
            .child(rule())
            .child(caption("Equal weight"))
            .child(number(
                percent(b.equal_weight_return_pct),
                13.,
                movement(b.equal_weight_return_pct),
            ));
        let page = ((height - 500.) / 45.).floor().clamp(4., 9.) as usize;
        let selected = self.explorer.navigation.list;
        let lists: Vec<List> = List::ALL
            .into_iter()
            .filter(|&list| {
                // A one-sided session should not waste a third of the screen on
                // an empty list. Keep every list reachable with the arrow keys.
                !market.leaders(list).is_empty() || list == selected
            })
            .collect();
        let table_width = width / lists.len() as f32;
        let tables = div()
            .flex()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .children(
                lists
                    .into_iter()
                    .map(|which| self.leader_table(market, which, page, table_width, cx)),
            );
        let detail = match market.leaders(selected).get(self.explorer.at) {
            Some(m) => row()
                .h(px(46.))
                .flex_none()
                .px_3()
                .gap_3()
                .bg(rgb(PANEL))
                .child(number(&m.instrument, 13., COPPER))
                .child(label(&m.sector, 12., MUTED).truncate())
                .child(spacer())
                .child(caption("Prior"))
                .child(number(format_inr(m.previous_close_paise), 12., INK))
                .child(caption("Last"))
                .child(number(format_inr(m.close_paise), 12., INK))
                .child(number(
                    percent(Some(m.return_pct)),
                    12.,
                    movement(Some(m.return_pct)),
                ))
                .when(width >= 1100., |s| {
                    s.child(rule()).child(caption("Shares")).child(number(
                        volume(m.volume),
                        12.,
                        INK,
                    ))
                })
                .when(self.board_symbol().is_some(), |s| {
                    s.child(item(
                        "leader-open",
                        "Open chart  G",
                        BoardCommand::OpenChart,
                        false,
                        cx,
                    ))
                }),
            None => row()
                .h(px(42.))
                .px_3()
                .bg(rgb(PANEL))
                .child(caption("No qualifying observations in the selected list.")),
        };
        let notes = row()
            .h(px(36.))
            .px_3()
            .gap_3()
            .flex_none()
            .border_t_1()
            .border_color(rgb(EDGE))
            .child(caption("Not compared"))
            .child(number(format!("{} missing", b.missing), 11., MUTED))
            .child(number(format!("{} stale", b.stale), 11., MUTED))
            .child(number(format!("{} no baseline", b.no_baseline), 11., MUTED))
            .child(rule())
            .child(number(
                format!("{} unmapped", report.unmapped.len()),
                11.,
                MUTED,
            ))
            .child(spacer())
            .child(tiny(
                "all-members",
                "Full breadth  →",
                Action::Panel(Some(Panel::Breadth)),
                false,
                cx,
            ));
        let mut content = col().flex_none().child(summary).child(coverage(b, 4.));
        if b.compared() > 0 {
            content = content.child(tables).child(detail);
        } else {
            content = content.child(guide("No comparable closes", "All rankings require prices on both common dates. Check your cutoff, price coverage and mapping. Missing returns remain unavailable."));
        }
        let chosen = market.leaders(selected).get(self.explorer.at);
        let plot = chosen.and_then(|m| market.trends.get(&m.instrument));
        let visual = if let Some(plot) = plot {
            let history = plot.bars();
            let last = &history[history.len() - 1];
            let heading = strip("Price & volume")
                .child(number(&last.instrument, 12., COPPER).truncate())
                .child(spacer())
                .child(caption(format!("{} sessions", history.len() - 1)))
                .child(number(percent(plot.change), 12., movement(plot.change)));
            let chart = col()
                .flex_1()
                .min_w_0()
                .border_r_1()
                .border_color(rgb(EDGE))
                .child(heading)
                .child(
                    row()
                        .flex_none()
                        .px_3()
                        .gap_2()
                        .h(px(26.))
                        .child(caption("Low"))
                        .child(number(format_inr(plot.low), 11., INK))
                        .child(caption("High"))
                        .child(number(format_inr(plot.high), 11., INK))
                        .child(spacer())
                        .child(caption("Through"))
                        .child(number(date(&last.date, true), 11., MUTED)),
                )
                .child(
                    col()
                        .flex_1()
                        .px_3()
                        .min_h_0()
                        .child(self.graph_with_cursor(plot.clone(), false, cx)),
                );
            let heat_width = (width * 0.46).max(392.);
            let heat = self
                .heatmap(&report.heatmap, heat_width, height, cx)
                .w(px(heat_width));
            div()
                .flex()
                .flex_none()
                .h(px(if height < 820. { 254. } else { 306. }))
                .child(chart)
                .child(heat)
        } else {
            self.heatmap(&report.heatmap, width, height, cx)
        };
        content = content.child(visual)
            .child(notes)
            .child(text_block(format!("Up to {} per list. Activity ranks positive share volume. Trends span up to 20 sessions through the cutoff, when available. No split adjustment or market-cap weighting.",report.limit),12.,QUIET).px_3().py_2());
        col().flex_1().min_h_0().child(
            col()
                .id("market-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(content),
        )
    }

    fn leader_table(
        &self,
        market: &Market,
        which: List,
        page: usize,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let leaders = market.leaders(which);
        let selected = self.explorer.navigation.list == which;
        let index = if selected { self.explorer.at } else { 0 };
        let start = index / page * page;
        let end = (start + page).min(leaders.len());
        let (title, id, previous, next, empty) = match which {
            List::Gainers => (
                "Gainers",
                "gainers",
                "gainers-prev",
                "gainers-next",
                "No advances",
            ),
            List::Losers => (
                "Losers",
                "losers",
                "losers-prev",
                "losers-next",
                "No declines",
            ),
            List::Active => (
                "Most active",
                "active",
                "active-prev",
                "active-next",
                "No positive volume",
            ),
        };
        let count = if leaders.is_empty() {
            "0".to_owned()
        } else {
            format!("{}–{end} of {}", start + 1, leaders.len())
        };
        let title = strip("")
            .gap_1()
            .child(item(
                id,
                title,
                BoardCommand::Leaders(which, 0),
                selected,
                cx,
            ))
            .child(spacer())
            .when(start > 0, |s| {
                s.child(item(
                    previous,
                    "←",
                    BoardCommand::Leaders(which, start.saturating_sub(page)),
                    false,
                    cx,
                ))
            })
            .child(caption(count))
            .when(end < leaders.len(), |s| {
                s.child(item(
                    next,
                    "→",
                    BoardCommand::Leaders(which, end),
                    false,
                    cx,
                ))
            });
        let mut table = col()
            .flex_1()
            .min_w_0()
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(title)
            .child(header(
                if which == List::Active {
                    "SHARES"
                } else if width >= 460. {
                    "PRIOR"
                } else {
                    "CLOSE"
                },
                "CHG %",
                width,
            ));
        if leaders.is_empty() {
            return table.child(caption(empty).px_3().py_3());
        }
        for (i, m) in leaders.iter().enumerate().take(end).skip(start) {
            let active = selected && i == index;
            let tint = movement(Some(m.return_pct));
            let second = match which {
                List::Active => volume(m.volume),
                _ if width >= 460. => format_inr(m.previous_close_paise),
                _ => format_inr(m.close_paise),
            };
            let symbol = col()
                .min_w_0()
                .flex_1()
                .child(
                    label(&m.instrument, 13., if active { COPPER } else { INK })
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .when(width < 590., |s| s.child(caption(&m.sector)));
            let line = row()
                .id((id, i))
                .px_3()
                .h(px(44.))
                .gap_2()
                .flex_none()
                .border_b_1()
                .border_color(rgb(GRID))
                .cursor_pointer()
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.action(Action::Board(BoardCommand::Leaders(which, i)), cx)
                }))
                .child(number(m.rank.to_string(), 11., QUIET).w(px(21.)))
                .child(symbol)
                .when(width >= 590., |s| {
                    s.child(label(&m.sector, 12., MUTED).min_w_0().flex_1().truncate())
                })
                .when(width >= 395., |s| {
                    s.child(div().w(px(54.)).h(px(20.)).when_some(
                        market.trends.get(&m.instrument),
                        |s, plot| {
                            let line: Vec<_> = plot.bars().iter().map(|b| b.close_paise).collect();
                            let color = match (line.first(), line.last()) {
                                (Some(a), Some(b)) if b > a => UP,
                                (Some(a), Some(b)) if b < a => DOWN,
                                _ => MUTED,
                            };
                            s.child(chart::sparkline(line, color))
                        },
                    ))
                })
                .when(width >= 460., |s| {
                    s.child(
                        number(format_inr(m.close_paise), 12., INK)
                            .w(px(78.))
                            .text_right()
                            .truncate(),
                    )
                })
                .child(
                    number(second, 12., MUTED)
                        .w(px(84.))
                        .text_right()
                        .truncate(),
                )
                .child(
                    number(percent(Some(m.return_pct)), 12., tint)
                        .w(px(71.))
                        .text_right()
                        .truncate(),
                );
            table = table.child(line);
        }
        table
    }

    fn heatmap(&self, cells: &[Sector], width: f32, height: f32, cx: &Context<Self>) -> Div {
        let columns = ((width / 252.).floor() as usize)
            .clamp(1, 6)
            .min(if cells.len() <= 2 { 1 } else { cells.len() });
        let cap = columns * 2;
        let start = self.explorer.navigation.heat_offset / cap * cap;
        let end = (start + cap).min(cells.len());
        let legend = row().gap_3().px_3().h(px(29.)).flex_none().children(
            [
                (-2., "−2%"),
                (-0.5, "−0.5%"),
                (0., "0%"),
                (0.5, "+0.5%"),
                (2., "+2%"),
            ]
            .map(|(val, text)| {
                row()
                    .gap_1()
                    .child(
                        div()
                            .h(px(12.))
                            .w(px(15.))
                            .bg(rgb(sector_tint(Some(val))))
                            .border_1()
                            .border_color(rgb(EDGE)),
                    )
                    .child(caption(text))
            }),
        );
        let heading = strip("Sector heatmap")
            .when(width >= 475., |s| {
                s.child(caption("Equal area   /   signed mean return"))
            })
            .child(spacer())
            .when(start > 0, |s| {
                s.child(item(
                    "sector-prev",
                    "←",
                    BoardCommand::SectorPage(start.saturating_sub(cap)),
                    false,
                    cx,
                ))
            })
            .when(!cells.is_empty(), |s| {
                s.child(caption(format!("{}–{end} of {}", start + 1, cells.len())))
            })
            .when(end < cells.len(), |s| {
                s.child(item(
                    "sector-next",
                    "→",
                    BoardCommand::SectorPage(end),
                    false,
                    cx,
                ))
            });
        let mut board = col().flex_none().gap_1().child(heading);
        if cells.is_empty() {
            return board.child(guide(
                "No classified sectors",
                "No sector membership is visible at this cutoff.",
            ));
        }
        for group in cells[start..end].chunks(columns) {
            board = board.child(
                row()
                    .gap_1()
                    .px_1()
                    .flex_none()
                    .children(group.iter().map(|cell| sector_cell(cell, height < 820.)))
                    .children((group.len()..columns).map(|_| spacer())),
            );
        }
        board.child(legend).pb_1()
    }
}
