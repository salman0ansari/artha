//! One full-width, keyboard-first screen. Only the visible page and the
//! selected instrument's dated preview are rendered, never the entire result.
use super::*;
use crate::desk::screens::{
    Command, EXAMPLES, Editor, Focus, Hit, LIMIT, LIST_PAGE, ListPicker, Report, Screens, page_size,
};

fn control(cmd: Command) -> Action {
    Action::Screens(cmd)
}

// The chooser and scope note retain the complete name. Keep both compact
// labels distinct from the All symbols action, even for a list named that.
fn list_caption(name: &str, width: f32) -> String {
    let limit = if width < 1050. { 14 } else { 23 };
    match name.char_indices().nth(limit) {
        Some((end, _)) => format!("List · {}…", name[..end].trim_end()),
        None => format!("List · {name}"),
    }
}

fn field(
    id: &'static str,
    input: &Editor,
    focus: Focus,
    active: bool,
    capacity: usize,
    cx: &Context<Desk>,
) -> impl IntoElement {
    let selected = active && input.selected && !input.text.is_empty();
    let (left, right) = input.visible(capacity);
    let prompt = if focus == Focus::Query {
        "Enter a comparison"
    } else if active {
        "YYYY-MM-DD"
    } else {
        "Latest"
    };
    let outer = row()
        .id(id)
        .h(px(32.))
        .px_2()
        .overflow_hidden()
        .cursor(CursorStyle::IBeam)
        .bg(rgb(BASE))
        .border_1()
        .border_color(rgb(if active { COPPER } else { EDGE }))
        .hover(|s| s.border_color(rgb(BLUE)))
        .on_click(cx.listener(move |d, _, _, cx| d.action(control(Command::Edit(focus)), cx)));
    outer
        .when(focus == Focus::Query, |s| s.flex_1().min_w_0())
        .when(focus == Focus::Date, |s| s.flex_none().w(px(128.)))
        .child(number(left, 13., INK).when(selected, |s| s.bg(rgb(0x5d452e))))
        .when(active && !selected, |s| {
            s.child(div().h(px(16.)).w(px(1.)).bg(rgb(COPPER)))
        })
        .child(number(right, 13., INK).when(selected, |s| s.bg(rgb(0x5d452e))))
        .when(input.text.is_empty(), |s| {
            s.child(number(prompt, 12., QUIET))
        })
}

fn editor(state: &Screens, width: f32, cx: &Context<Desk>) -> Div {
    let active = |field| state.focus == field && !state.busy();
    let input = row()
        .h(px(52.))
        .px_3()
        .gap_3()
        .flex_none()
        .child(label("Expression", 12., MUTED))
        .child(field(
            "screen-expression",
            &state.query,
            Focus::Query,
            active(Focus::Query),
            ((width - 500.) / 8.).clamp(32., 512.) as usize,
            cx,
        ))
        .child(label("Through", 12., MUTED))
        .child(field(
            "screen-cutoff",
            &state.date,
            Focus::Date,
            active(Focus::Date),
            10,
            cx,
        ))
        .child(button(
            "run-screen",
            if state.busy() {
                "Scanning…"
            } else {
                "Run screen"
            },
            control(Command::Run),
            if state.busy() {
                Tone::Disabled
            } else {
                Tone::Primary
            },
            cx,
        ));
    let scope = row()
        .h(px(35.))
        .flex_none()
        .gap_2()
        .px_3()
        .child(caption("SCOPE"))
        .child(tiny(
            "screen-all",
            "All symbols",
            control(Command::Watch(false)),
            !state.watch,
            cx,
        ))
        .child(
            row()
                .id("screen-watch")
                .h(px(23.))
                .px(px(7.))
                .max_w(px(if width < 1050. { 142. } else { 208. }))
                .min_w_0()
                .cursor_pointer()
                .when(state.watch, |s| {
                    s.bg(rgb(TINT)).border_b_1().border_color(rgb(COPPER))
                })
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(|d, _, _, cx| d.action(control(Command::Watch(true)), cx)))
                .child(
                    label(
                        list_caption(&state.list_name, width),
                        12.,
                        if state.watch { COPPER } else { MUTED },
                    )
                    .truncate(),
                ),
        )
        .child(tiny(
            "choose-screen-list",
            "Choose list…",
            control(Command::Lists),
            false,
            cx,
        ))
        .child(rule())
        .child(caption("Try"))
        .children(
            ["Above SMA 20", "Momentum + volume", "RSI below 30"]
                .into_iter()
                .zip(EXAMPLES)
                .map(|(name, expression)| {
                    tiny(name, name, control(Command::Example(expression)), false, cx)
                }),
        )
        .child(spacer())
        .when(width >= 1050., |s| {
            s.child(caption(if state.busy() {
                "Esc to cancel"
            } else if state.focus == Focus::Results {
                "Ctrl + Enter to rerun"
            } else {
                "Enter to run"
            }))
        });
    let membership;
    let (note, ink) = if let Some(problem) = state.problem() {
        (problem, DOWN)
    } else if state.busy() {
        (
            "Reading stored observations…   Esc returns immediately and discards this run.",
            COPPER,
        )
    } else if let Some(name) = state.scope() {
        let mut counts = String::new();
        if let Some(r) = state.result.as_ref().filter(|_| state.current()) {
            let unit = if r.members == 1 { "member" } else { "members" };
            counts = format!("{} current {unit} · ", r.members);
            if r.scanned < r.members {
                counts.push_str(&format!(
                    "{} without eligible prices · ",
                    r.members - r.scanned
                ));
            }
        }
        membership = format!("{name}   /   {counts}Cutoff applies to prices, not membership.");
        (membership.as_str(), MUTED)
    } else {
        (
            "Optional cutoff: YYYY-MM-DD, inclusive. Each symbol uses its own last stored session. No forward fill.",
            MUTED,
        )
    };
    col()
        .flex_none()
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(EDGE))
        .child(input)
        .child(scope)
        .child(
            row()
                .px_3()
                .h(px(29.))
                .child(label(note, 12., ink).truncate()),
        )
}

fn lists(picker: &ListPicker, state: &Screens, cx: &Context<Desk>) -> Div {
    let start = picker.at / LIST_PAGE * LIST_PAGE;
    let end = (start + LIST_PAGE).min(picker.match_count());
    let panel = col()
        .id("screen-lists")
        .w(px(704.))
        .bg(rgb(PANEL))
        .shadow_lg()
        .border_1()
        .border_color(rgb(EDGE))
        .on_mouse_down_out(cx.listener(|d, _, _, cx| d.action(control(Command::Close), cx)))
        .child(
            row()
                .h(px(43.))
                .px_3()
                .gap_3()
                .bg(rgb(STRIP))
                .child(label("Choose watchlist", 14., INK).font_weight(FontWeight::SEMIBOLD))
                .child(spacer())
                .child(button(
                    "list-cancel",
                    "Cancel   Esc",
                    control(Command::Close),
                    Tone::Quiet,
                    cx,
                )),
        )
        .child(
            row()
                .h(px(43.))
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(rgb(EDGE))
                .child(number("›", 16., COPPER))
                .child(label(&picker.filter, 13., INK).truncate())
                .child(div().h(px(16.)).w(px(1.)).bg(rgb(COPPER)))
                .when(picker.filter.is_empty(), |s| {
                    s.child(label("Type to filter watchlists", 13., QUIET))
                }),
        );
    let panel = if let Some(note) = picker.message() {
        panel.child(label(note, 13., MUTED).truncate().p_4())
    } else {
        panel.children((start..end).filter_map(|i| {
            let name = picker.name(i)?;
            let active = picker.at == i;
            Some(
                row()
                    .id(("screen-list", i))
                    .h(px(36.))
                    .px_3()
                    .gap_3()
                    .border_l_2()
                    .border_color(rgb(if active { COPPER } else { PANEL }))
                    .when(active, |s| s.bg(rgb(FOCUS)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(move |d, _, _, cx| d.action(control(Command::PickList(i)), cx)),
                    )
                    .child(
                        number(name, 13., if active { COPPER } else { INK })
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .when(state.scope() == Some(name), |s| s.child(caption("Current"))),
            )
        }))
    };
    let footer = row()
        .h(px(39.))
        .gap_2()
        .px_3()
        .bg(rgb(STRIP))
        .child(caption(
            "↑ ↓   Select       Enter   Use list       Ctrl + U   Clear",
        ))
        .child(spacer())
        .when(
            picker.match_count() > LIST_PAGE && picker.message().is_none(),
            |s| {
                s.child(caption(format!(
                    "{}–{end} of {}",
                    start + 1,
                    picker.match_count()
                )))
                .child(button(
                    "screen-list-prev",
                    "Previous",
                    control(Command::ListPage(start.saturating_sub(LIST_PAGE))),
                    if start > 0 {
                        Tone::Quiet
                    } else {
                        Tone::Disabled
                    },
                    cx,
                ))
                .child(button(
                    "screen-list-next",
                    "Next",
                    control(Command::ListPage(end)),
                    if end < picker.match_count() {
                        Tone::Quiet
                    } else {
                        Tone::Disabled
                    },
                    cx,
                ))
            },
        );
    col()
        .absolute()
        .inset_0()
        .occlude()
        .bg(gpui::rgba(0x030711ba))
        .pt(px(88.))
        .items_center()
        .child(panel.child(footer))
}

fn help(state: &Screens, cx: &Context<Desk>) -> Div {
    let mut body = col()
        .flex_1()
        .min_h_0()
        .px_4()
        .pt_4()
        .gap_3()
        .when(state.result.is_none(), |s| {
            s.child(label("Build a screen", 16., INK).font_weight(FontWeight::SEMIBOLD))
                .child(label(
                    "Choose an expression or type your own, then run it against daily NSE and BSE prices.",
                    13.,
                    MUTED,
                ))
        });
    for (name, expression, hint) in [
        (
            "All observations",
            "volume >= 0",
            "Include symbols with a stored bar.",
        ),
        (
            "Price trend",
            "close > sma20 AND sma20 > sma50",
            "Compare prices and averages in INR.",
        ),
        (
            "Session returns",
            "return5_pct >= 2 AND return20_pct > 0",
            "Use percentages without a % sign.",
        ),
        (
            "Relative strength",
            "rsi14 >= 40 AND rsi14 < 60",
            "Missing indicators do not qualify.",
        ),
    ] {
        body = body.child(
            row()
                .h(px(38.))
                .gap_3()
                .border_b_1()
                .border_color(rgb(GRID))
                .child(label(name, 12., INK).w(px(132.)))
                .child(
                    row()
                        .id(name)
                        .w(px(338.))
                        .h_full()
                        .cursor_pointer()
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.action(control(Command::Example(expression)), cx)
                        }))
                        .child(number(expression, 13., BLUE)),
                )
                .child(label(hint, 12., MUTED).truncate()),
        );
    }
    body.child(number(
        "close   sma20   sma50   volume   rsi14   return1_pct   return5_pct   return20_pct",
        12.,
        MUTED,
    ))
    .child(label(
        "Use <   <=   =   !=   >=   >   and join up to 12 comparisons with AND.",
        12.,
        QUIET,
    ))
    .when(state.busy(), |s| s.opacity(0.65))
}

fn metric(value: Option<f64>) -> String {
    value.map_or_else(|| "—".to_owned(), |v| format_inr(v.round() as i64))
}

fn cells(hit: Option<&Hit>, width: f32, active: bool) -> Div {
    let q = hit.map(|v| &v.row.latest);
    let num = |title: &str, value: String, color: u32, w| {
        if hit.is_some() {
            number(value, 12., color)
        } else {
            caption(title)
        }
        .w(px(w))
        .flex_none()
        .text_right()
        .truncate()
    };
    let change = |title: &str, v: Option<f64>| num(title, percent(v), movement(v), 74.);
    let mut line = row()
        .gap_2()
        .flex_1()
        .min_w_0()
        .child(
            if let Some(hit) = hit {
                label(&hit.row.instrument, 12., if active { COPPER } else { INK })
                    .font_weight(FontWeight::SEMIBOLD)
            } else {
                caption("SYMBOL")
            }
            .flex_1()
            .min_w_0()
            .truncate(),
        )
        .child(
            if let Some(q) = q {
                number(date(&q.date, true), 12., MUTED)
            } else {
                caption("OBSERVED")
            }
            .w(px(94.))
            .flex_none(),
        );
    if let Some(hit) = hit {
        let trend = hit.plot.bars().iter().map(|b| b.close_paise).collect();
        line = line.child(chart::sparkline(trend, movement(hit.plot.change)));
    } else {
        line = line.child(caption("TREND").w(px(54.)).flex_none().text_center());
    }
    line.child(num(
        "CLOSE  ₹",
        q.map_or_else(String::new, |v| format_inr(v.close_paise)),
        INK,
        100.,
    ))
    .child(change("1S", q.and_then(|v| v.return_1_pct)))
    .child(change("5S", q.and_then(|v| v.return_5_pct)))
    .child(change("20S", q.and_then(|v| v.return_20_pct)))
    .when(width >= 1030., |s| {
        s.child(num(
            "SMA 20",
            metric(q.and_then(|v| v.sma_20_paise)),
            MA,
            90.,
        ))
    })
    .when(width >= 1140., |s| {
        s.child(num(
            "SMA 50",
            metric(q.and_then(|v| v.sma_50_paise)),
            MA,
            90.,
        ))
    })
    .child(num(
        "RSI 14",
        q.and_then(|v| v.rsi_14)
            .map_or_else(|| "—".into(), |r| format!("{r:.2}")),
        LILAC,
        62.,
    ))
    .child(num(
        "VOLUME",
        hit.map_or_else(String::new, |v| volume(v.row.volume)),
        MUTED,
        107.,
    ))
}

fn table(state: &Screens, report: &Report, width: f32, height: f32, cx: &Context<Desk>) -> Div {
    let page = page_size(height);
    let n = report.hits.len();
    let start = state.at / page * page;
    let end = (start + page).min(n);
    let current = state.current();
    let label_text = if current { "Results" } else { "Previous run" };
    let date_text = if report.through.is_empty() {
        "Latest stored".to_owned()
    } else {
        format!("Through {}", report.through)
    };
    let title = row()
        .h(px(37.))
        .flex_none()
        .gap_3()
        .px_3()
        .bg(rgb(STRIP))
        .child(
            label(label_text, 13., if current { INK } else { COPPER })
                .font_weight(FontWeight::SEMIBOLD),
        )
        .child(number(
            format!("{} matched / {} priced", report.matches, report.scanned),
            12.,
            INK,
        ))
        .child(rule())
        .child(
            caption(report.list.as_ref().map_or_else(
                || "All symbols".to_owned(),
                |name| list_caption(name, width),
            ))
            .max_w(px(if width < 1050. { 132. } else { 220. }))
            .min_w_0(),
        )
        .child(number(date_text, 12., MUTED))
        .child(spacer())
        .when(report.matches > LIMIT, |s| {
            s.child(label("First 1,000 by symbol", 11., COPPER))
        })
        .when(n > 0, |s| {
            s.child(number(format!("{}–{end} of {n}", start + 1), 11., MUTED))
        })
        .when(n > page, |s| {
            s.child(button(
                "screens-prev",
                "Previous",
                control(Command::Select(start.saturating_sub(page))),
                if current && start > 0 {
                    Tone::Quiet
                } else {
                    Tone::Disabled
                },
                cx,
            ))
            .child(button(
                "screens-next",
                "Next",
                control(Command::Select(end)),
                if current && end < n {
                    Tone::Quiet
                } else {
                    Tone::Disabled
                },
                cx,
            ))
        });
    let output = col().flex_none().child(title);
    if !current {
        return output.child(
            row()
                .px_3()
                .gap_3()
                .h(px(37.))
                .child(caption("Last expression").flex_none())
                .child(
                    number(&report.expression, 12., MUTED)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .when(!state.busy(), |s| {
                    s.child(label("Run to refresh results", 12., COPPER).flex_none())
                }),
        );
    }
    if n == 0 {
        let (title, hint) = if report.list.is_some() && report.members == 0 {
            (
                "Empty watchlist",
                "This watchlist has no members. Choose another list or All symbols.",
            )
        } else if report.scanned == 0 {
            (
                "No priced symbols",
                "No stored prices in this scope through the chosen date.",
            )
        } else {
            (
                "No matches",
                "Try a broader expression or a later cutoff. Missing indicators cannot match.",
            )
        };
        return output.child(
            col()
                .p_4()
                .gap_2()
                .child(label(title, 16., INK))
                .child(label(hint, 13., MUTED)),
        );
    }
    output
        .child(row().h(px(28.)).px_3().child(cells(None, width, false)))
        .children((start..end).map(|index| {
            let selected = index == state.at;
            row()
                .id(("screens-hit", index))
                .h(px(32.))
                .flex_none()
                .pl(px(10.))
                .pr_3()
                .border_l_2()
                .border_t_1()
                .border_color(rgb(GRID))
                .when(selected, |s| {
                    s.bg(rgb(FOCUS))
                        .border_color(rgb(if state.focus == Focus::Results {
                            COPPER
                        } else {
                            EDGE
                        }))
                })
                .when(!selected, |s| s.hover(|s| s.bg(rgb(HOVER))))
                .cursor_pointer()
                .on_click(
                    cx.listener(move |d, _, _, cx| d.action(control(Command::Select(index)), cx)),
                )
                .child(cells(Some(&report.hits[index]), width, selected))
        }))
}

impl Desk {
    fn screen_preview(&self, hit: &Hit, cx: &Context<Self>) -> Div {
        let bar = &hit.row.latest;
        let start = &hit.plot.bars()[0].date;
        let heading = strip("Price & volume")
            .child(number(&hit.row.instrument, 12., COPPER).truncate())
            .child(spacer())
            .child(number(
                format!("{}  →  {}", date(start, true), date(&bar.date, true)),
                11.,
                MUTED,
            ))
            .child(rule())
            .child(number(
                percent(hit.plot.change),
                12.,
                movement(hit.plot.change),
            ));
        let chart = col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(heading)
            .child(
                col()
                    .pt_2()
                    .px_3()
                    .flex_1()
                    .min_h_0()
                    .child(self.graph_with_cursor(hit.plot.clone(), false, cx)),
            );
        let detail =
            col()
                .w(px(285.))
                .flex_none()
                .bg(rgb(PANEL))
                .child(strip("Observed close").child(spacer()).child(
                    number(format!("₹{}", format_inr(bar.close_paise)), 13., INK).truncate(),
                ))
                .child(
                    row()
                        .h(px(32.))
                        .px_3()
                        .gap_2()
                        .child(caption("SMA 20"))
                        .child(number(metric(bar.sma_20_paise), 12., MA).truncate())
                        .child(spacer())
                        .child(caption("SMA 50"))
                        .child(number(metric(bar.sma_50_paise), 12., MA).truncate()),
                )
                .child(
                    row()
                        .h(px(32.))
                        .px_3()
                        .gap_2()
                        .child(caption("Volume"))
                        .child(number(volume(hit.row.volume), 12., INK).truncate())
                        .child(spacer())
                        .child(caption("RSI 14"))
                        .child(number(
                            bar.rsi_14.map_or_else(|| "—".into(), |v| format!("{v:.2}")),
                            12.,
                            LILAC,
                        )),
                )
                .child(col().flex_1().min_h_0())
                .child(
                    col()
                        .p_3()
                        .gap_2()
                        .child(label("Desk uses the latest stored session.", 12., MUTED))
                        .child(button(
                            "screens-open",
                            "Open latest chart",
                            control(Command::Chart),
                            Tone::Secondary,
                            cx,
                        )),
                );
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .border_t_1()
            .border_color(rgb(EDGE))
            .child(chart)
            .child(detail)
    }

    pub(in crate::ui) fn screen_panel(
        &self,
        state: &Screens,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let demo = self.view.demo;
        let header = row()
            .h(px(46.))
            .px_3()
            .gap_3()
            .flex_none()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(wordmark())
            .child(rule())
            .child(label("Market", 13., MUTED))
            .child(caption("/"))
            .child(label("Screens", 15., INK).font_weight(FontWeight::SEMIBOLD))
            .child(spacer())
            .child(
                label(
                    if demo {
                        "SYNTHETIC DEMO  /  NOT LIVE"
                    } else {
                        "LOCAL  /  NOT LIVE"
                    },
                    11.,
                    if demo { COPPER } else { MUTED },
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(rule())
            .child(button(
                "screens-exit",
                "Back   Esc",
                control(Command::Close),
                Tone::Secondary,
                cx,
            ));
        let mut body = col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(header)
            .child(editor(state, width, cx));
        if let Some(report) = &state.result {
            body = body.child(table(state, report, width, height, cx));
            if let Some(hit) = state.chosen() {
                body = body.child(self.screen_preview(hit, cx));
            } else {
                body = body.child(help(state, cx));
            }
        } else {
            body = body.child(help(state, cx));
        }
        let keys = if state.busy() {
            "Esc   Cancel screen"
        } else if state.focus == Focus::Results {
            "↑↓   Select     PgUp / PgDn   Page     Enter   Latest chart     Ctrl + P   Lists     Ctrl + Space   Scope     Esc   Back"
        } else {
            "Tab   Field     Ctrl + V   Paste     Ctrl + P   Lists     Ctrl + Space   Scope     Enter   Run     Esc   Back"
        };
        body.child(
            row()
                .h(px(29.))
                .px_3()
                .gap_3()
                .flex_none()
                .border_t_1()
                .border_color(rgb(EDGE))
                .bg(rgb(PANEL))
                .child(label(
                    "Daily   /   INR   /   IST      S = session",
                    11.,
                    MUTED,
                ))
                .child(spacer())
                .child(label(keys, 11., MUTED)),
        )
        .when_some(state.picker.as_ref(), |body, picker| {
            body.child(lists(picker, state, cx))
        })
    }
}
