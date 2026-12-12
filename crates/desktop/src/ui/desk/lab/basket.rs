//! The universe and optional comparison are explicit. Ranking rows use the
//! actual signal close, not the next day's fill or current constituents.
use super::*;
use crate::lab::basket::{Command as B, Details, LIST, Selection, TABLE, Tape};
use artha_analytics::basket::Shortfall;

fn keycap(
    id: &'static str,
    text: &'static str,
    command: B,
    on: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    control(id, text, LabCommand::Basket(command), on, cx)
}

pub(super) fn controls(lab: &Lab, state: &Selection, width: f32, cx: &Context<Desk>) -> Div {
    let n = state.visible.len();
    let start = state.at / LIST * LIST;
    let end = (start + LIST).min(n);
    let head = strip("Universe")
        .child(caption(format!("{} selected", state.members.len())))
        .child(spacer())
        .child(keycap(
            "basket-selected",
            "Only selected",
            B::Members,
            state.only_members,
            cx,
        ))
        .child(keycap("basket-clear", "Clear", B::Clear, false, cx));
    let mut choices = col().flex_none().child(
        row()
            .px_3()
            .py_2()
            .gap_1()
            .child(field(lab, 0, cx))
            .when(start > 0, |s| {
                s.child(keycap("basket-prev", "←", B::ListPage(true), false, cx))
            })
            .child(caption(if n == 0 {
                "0".into()
            } else {
                format!("{}–{end} / {n}", start + 1)
            }))
            .when(end < n, |s| {
                s.child(keycap("basket-next", "→", B::ListPage(false), false, cx))
            }),
    );
    if n == 0 {
        choices = choices.child(paragraph("No matching stocks.", QUIET).px_3().py_1());
    }
    for i in start..end {
        let key = &state.inventory[state.visible[i]];
        let included = state.members.contains(key);
        let reference = state.benchmark.as_ref() == Some(key);
        let active = i == state.at;
        let toggle = row()
            .id(("basket-member", i))
            .h_full()
            .min_w_0()
            .flex_1()
            .gap_2()
            .px_3()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(
                cx.listener(move |d, _, _, cx| d.lab_command(LabCommand::Basket(B::Toggle(i)), cx)),
            )
            .child(number(
                if included { "[x]" } else { "[ ]" },
                11.,
                if included { COPPER } else { QUIET },
            ))
            .child(number(key, 12., if included { INK } else { MUTED }).truncate());
        let compare = row()
            .id(("basket-reference", i))
            .h_full()
            .px_3()
            .cursor_pointer()
            .when(reference, |s| s.bg(rgb(0x332d46)))
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(cx.listener(move |d, _, _, cx| {
                d.lab_command(LabCommand::Basket(B::Compare(Some(i))), cx)
            }))
            .child(label(
                if reference { "Benchmark" } else { "Compare" },
                11.,
                if reference { LILAC } else { QUIET },
            ));
        choices = choices.child(
            row()
                .h(px(26.))
                .flex_none()
                .border_b_1()
                .border_color(rgb(GRID))
                .when(active, |s| s.bg(rgb(FOCUS)))
                .child(toggle)
                .child(compare),
        );
    }
    choices = choices.child(
        row()
            .h(px(29.))
            .px_3()
            .gap_2()
            .child(caption("Baseline"))
            .child(label("Equal-weight hold", 11., BLUE))
            .when_some(state.benchmark.as_ref(), |s, key| {
                s.child(caption("+"))
                    .child(number(key, 11., LILAC).truncate())
                    .child(keycap("basket-no-ref", "×", B::Compare(None), false, cx))
            }),
    );
    let method = strip("Allocation")
        .child(spacer())
        .child(keycap(
            "basket-ew",
            "Equal",
            B::Mode(false),
            !state.momentum,
            cx,
        ))
        .child(keycap(
            "basket-momentum",
            "Momentum",
            B::Mode(true),
            state.momentum,
            cx,
        ));
    let params = div()
        .flex()
        .flex_none()
        .gap_2()
        .px_3()
        .py_2()
        .child(field(lab, 7, cx))
        .when(state.momentum, |s| {
            s.child(field(lab, 8, cx)).child(field(lab, 9, cx))
        });
    let dates = strip("Shared sessions").child(spacer()).child(control(
        "reset-dates",
        "All dates",
        LabCommand::ResetDates,
        false,
        cx,
    ));
    let execution = strip("Capital & costs")
        .child(spacer())
        .child(caption("100 bp = 1%"));
    let help = "Whole shares. Rebalance counts observed sessions. Both comparisons start at the first eligible open.";
    let controls = col()
        .id("basket-inputs")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&lab.scroll)
        .child(head)
        .child(choices)
        .child(dates)
        .child(pairs(lab, 1, 3, cx))
        .child(method)
        .child(params)
        .child(execution)
        .child(pairs(lab, 3, 7, cx))
        .child(paragraph(help, QUIET).px_3().pb_3().flex_none());
    col()
        .w(px(width))
        .flex_none()
        .bg(rgb(PANEL))
        .border_r_1()
        .border_color(rgb(EDGE))
        .child(controls)
}

pub(super) fn review(state: &Selection, error: Option<&str>, loading: bool) -> Div {
    let members = state.members.iter().map(|key| {
        number(key, 12., INK)
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(rgb(GRID))
    });
    let help = "Select 2–64 stocks with the checkboxes or Space. Compare adds a separate buy-and-hold benchmark without changing membership. A separate benchmark counts toward the 64-instrument limit.";
    let rules = if state.momentum {
        "Momentum ranks observed close returns over your lookback, then targets equal weights in the top N at the next observed open."
    } else {
        "Equal weight targets all selected names at the next observed open, then rebalances after the specified number of sessions."
    };
    let status = if loading {
        "Checking authorized histories"
    } else if error.is_some() {
        "Cannot replay this basket"
    } else {
        "Review the stock basket, then run"
    };
    let eligibility = "All histories must have identical dates inside the window. Missing sessions are not filled. The simulation permission check covers each full instrument first.";
    let instructions = col()
        .p_4()
        .gap_2()
        .flex_none()
        .child(label(status, 16., INK).font_weight(FontWeight::SEMIBOLD))
        .when_some(error, |s, issue| s.child(paragraph(issue, DOWN)))
        .child(paragraph(help, MUTED).max_w(px(690.)))
        .child(paragraph(rules, MUTED).max_w(px(690.)))
        .child(paragraph(eligibility, QUIET).max_w(px(690.)));
    let selection = strip("Members")
        .child(caption(state.members.len().to_string()))
        .child(spacer())
        .child(label("Equal-weight hold", 12., BLUE))
        .when_some(state.benchmark.as_ref(), |s, key| {
            s.child(number(format!("+ {key}"), 12., LILAC))
        });
    let details = col()
        .id("basket-review")
        .size_full()
        .overflow_y_scroll()
        .child(instructions)
        .child(selection)
        .children(members);
    col().flex_1().min_h_0().min_w_0().child(details)
}

pub(super) fn tabs(state: &Selection, daily: bool, cx: &Context<Desk>) -> Div {
    let ledger = state.tape == Tape::Ledger;
    row()
        .gap_1()
        .child(keycap(
            "basket-ranks",
            "Decisions",
            B::Tape(Tape::Decisions),
            state.tape == Tape::Decisions,
            cx,
        ))
        .child(keycap(
            "basket-holdings",
            "End holdings",
            B::Tape(Tape::Holdings),
            state.tape == Tape::Holdings,
            cx,
        ))
        .child(control(
            "lab-fills",
            "Fills",
            LabCommand::Tape(false),
            ledger && !daily,
            cx,
        ))
        .child(control(
            "lab-marks",
            "Daily marks",
            LabCommand::Tape(true),
            ledger && daily,
            cx,
        ))
}

fn columns(names: &[&str]) -> Div {
    row()
        .h(px(24.))
        .px_3()
        .gap_2()
        .bg(rgb(PANEL))
        .flex_none()
        .child(caption("STOCK").w(px(135.)))
        .children(names.iter().map(|name| col_head(name)))
}

fn holding_rows(
    details: &Details,
    out: &Outcome,
    range: std::ops::Range<usize>,
    height: f32,
) -> Div {
    let mut body =
        col()
            .flex_none()
            .child(columns(&["SHARES", "LAST CLOSE", "VALUE INR", "% EQUITY"]));
    if details.positions.is_empty() {
        return body.child(
            paragraph("No open positions at the final close.", MUTED)
                .px_3()
                .py_2(),
        );
    }
    let end = out.report.result.ending_equity;
    for p in &details.positions[range] {
        let weight = if end == 0 {
            "—".into()
        } else {
            format!("{:.2}%", p.market_value_paise as f64 * 100. / end as f64)
        };
        body = body.child(
            row()
                .h(px(height))
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(rgb(GRID))
                .child(number(&p.instrument, 12., INK).w(px(135.)).truncate())
                .child(cell(volume(p.shares), INK))
                .child(cell(format_inr(p.last_close_paise), MUTED))
                .child(cell(format_inr(p.market_value_paise), COPPER))
                .child(cell(weight, BLUE)),
        );
    }
    let final_cash = out.report.result.equity.last().unwrap().cash;
    body.child(
        row()
            .h(px(30.))
            .px_3()
            .gap_3()
            .child(caption(format!("Marked at {} close", out.report.last_date)))
            .child(spacer())
            .child(caption(format!(
                "Cash   INR {}",
                out.report.unit.cash(final_cash)
            )))
            .child(caption(format!(
                "Net equity   INR {}",
                out.report.unit.cash(end)
            ))),
    )
}

fn decision_rows(
    data: &artha_analytics::basket::BasketDecision,
    range: std::ops::Range<usize>,
    height: f32,
    compact: bool,
) -> Div {
    let momentum = data.lookback_start.is_some();
    let mut labels = Vec::new();
    if momentum && !compact {
        labels.push("ANCHOR");
    }
    labels.push("CLOSE");
    if momentum {
        labels.push("RETURN");
    }
    labels.push("OPEN");
    if !compact {
        labels.push("BUY BUDGET");
    }
    labels.extend(["TARGET", "HELD", "STATUS"]);
    let mut body = col().flex_none().child(columns(&labels));
    for (offset, rank) in data.ranking[range.clone()].iter().enumerate() {
        let target = data
            .execution
            .as_ref()
            .and_then(|e| e.targets.iter().find(|t| t.instrument == rank.instrument));
        let (status, color) = if !rank.selected {
            ("Out", QUIET)
        } else if let Some(t) = target {
            match t.shortfall {
                None => ("Met", UP),
                Some(Shortfall::TargetBelowOneShare) => ("< 1 share", COPPER),
                Some(Shortfall::InsufficientCashAfterCosts) => ("Cash cap", COPPER),
            }
        } else {
            ("Pending", COPPER)
        };
        let dash = || "—".to_string();
        let idx = range.start + offset + 1;
        body = body.child(
            row()
                .px_3()
                .gap_2()
                .h(px(height))
                .border_b_1()
                .border_color(rgb(GRID))
                .when(rank.selected, |s| s.bg(rgb(0x12212c)))
                .child(
                    number(
                        format!("{idx:02}  {}", rank.instrument),
                        11.,
                        if rank.selected { INK } else { MUTED },
                    )
                    .w(px(135.))
                    .truncate(),
                )
                .when(momentum && !compact, |s| {
                    s.child(cell(
                        rank.start_close_paise.map_or_else(dash, format_inr),
                        MUTED,
                    ))
                })
                .child(cell(format_inr(rank.close_paise), INK))
                .when(momentum, |s| {
                    s.child(cell(percent(rank.return_pct), movement(rank.return_pct)))
                })
                .child(cell(
                    target.map_or_else(dash, |t| format_inr(t.open_paise)),
                    MUTED,
                ))
                .when(!compact, |s| {
                    s.child(cell(
                        target.map_or_else(dash, |t| format_inr(t.buy_budget_paise)),
                        MUTED,
                    ))
                })
                .child(cell(
                    target.map_or_else(dash, |t| volume(t.target_shares)),
                    MUTED,
                ))
                .child(cell(
                    target.map_or_else(dash, |t| volume(t.actual_shares)),
                    INK,
                ))
                .child(label(status, 11., color).flex_1().text_right()),
        );
    }
    let footer = row()
        .h(px(30.))
        .px_3()
        .gap_3()
        .when_some(data.lookback_start.as_ref(), |s, d| {
            s.child(caption(format!("Anchor {d}")))
        })
        .child(caption(format!("Signal {}", data.signal_date)))
        .child(spacer());
    body.child(if let Some(e) = &data.execution {
        footer
            .child(caption(format!("Open {}", e.date)))
            .when(!compact, |s| {
                s.child(caption(format!(
                    "Opening equity  INR {}",
                    format_inr(e.opening_equity_paise)
                )))
            })
            .child(caption(format!(
                "Target per name  INR {}",
                format_inr(e.target_per_asset_paise)
            )))
    } else {
        footer.child(label("No next open · not filled", 11., COPPER))
    })
}

pub(super) fn bottom(
    lab: &Lab,
    state: &Selection,
    out: &Outcome,
    width: f32,
    height: f32,
    cx: &Context<Desk>,
) -> Div {
    let Some(details) = &out.report.basket else {
        return paragraph("No basket result for this selection.", QUIET);
    };
    let n = state.row_count(out, lab.cursor);
    let start = (state.page * TABLE).min(n);
    let end = (start + TABLE).min(n);
    let decisions = state.tape == Tape::Decisions;
    let heading = row()
        .h(px(32.))
        .px_2()
        .gap_1()
        .bg(rgb(STRIP))
        .flex_none()
        .child(tabs(state, lab.daily, cx))
        .child(spacer())
        .when(decisions, |s| {
            s.child(keycap("prior-decision", "‹", B::Decision(true), false, cx))
                .child(caption("Rebalance"))
                .child(keycap("next-decision", "›", B::Decision(false), false, cx))
        })
        .when(start > 0, |s| {
            s.child(keycap("rank-back", "←", B::Page(true), false, cx))
        })
        .when(n > 0, |s| {
            s.child(caption(format!("{}–{end} / {n}", start + 1)))
        })
        .when(end < n, |s| {
            s.child(keycap("rank-forward", "→", B::Page(false), false, cx))
        });
    let line = if height < 740. { 22. } else { 25. };
    let body = if !decisions {
        holding_rows(details, out, start..end, line)
    } else if let Some(d) = state.decision(out, lab.cursor) {
        decision_rows(d, start..end, line, width < 800.)
    } else {
        paragraph(
            "Warm-up: no allocation signal at this close. Use the next rebalance arrow.",
            MUTED,
        )
        .px_3()
        .py_2()
    };
    col().flex_none().child(heading).child(body)
}
