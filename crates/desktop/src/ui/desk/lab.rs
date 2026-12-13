mod basket;
mod bundles;
mod forward;
mod plot;

use super::*;
use crate::lab::basket::{Command as BasketCommand, Tape as BasketTape};
use crate::lab::{Command as LabCommand, Lab, MODELS_PER_PAGE, Outcome, title};
use crate::lab::{Ledger, Unit};
use artha_analytics::Side;

fn control(
    id: &'static str,
    text: &'static str,
    cmd: LabCommand,
    active: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    tiny(id, text, Action::Lab(cmd), active, cx)
}

fn decline(value: f64) -> String {
    if value == 0. {
        "0.00%".into()
    } else {
        format!("−{value:.2}%")
    }
}

fn paragraph(text: impl Into<String>, ink: u32) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(ink))
        .line_height(px(18.))
        .child(text.into())
}

fn field(lab: &Lab, index: usize, cx: &Context<Desk>) -> Div {
    let cell = &lab.form.fields[index];
    let editing = lab.editing == Some(index);
    let empty = cell.value.is_empty();
    let value = if empty && (index == 1 || index == 2) {
        "All dates"
    } else {
        cell.value.as_str()
    };
    if (lab.library.is_some() && index > 2) || (lab.form.spot.is_some() && index == 0) {
        return col()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(caption(&cell.label))
            .child(number(value, 13., MUTED).truncate());
    }
    let edit = row()
        .id(("lab-input", index))
        .px_2()
        .h(px(27.))
        .gap_1()
        .bg(rgb(BASE))
        .border_1()
        .border_color(rgb(if editing { COPPER } else { EDGE }))
        .cursor(CursorStyle::IBeam)
        .hover(|s| s.border_color(rgb(BLUE)))
        .on_click(cx.listener(move |d, _, _, cx| d.lab_command(LabCommand::Focus(index), cx)))
        .child(
            number(value, 12., if empty { QUIET } else { INK })
                .truncate()
                .when(editing && lab.replace, |s| s.bg(rgb(0x5d452e))),
        )
        .when(editing && !lab.replace, |s| {
            s.child(div().h(px(14.)).w(px(1.)).bg(rgb(COPPER)))
        });
    col()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(caption(&cell.label))
        .child(edit)
}

fn pairs(lab: &Lab, start: usize, end: usize, cx: &Context<Desk>) -> Div {
    let mut body = col().flex_none().gap_1().px_3().py_2();
    for index in (start..end).step_by(2) {
        body = body.child(
            div()
                .flex()
                .gap_2()
                .child(field(lab, index, cx))
                .when(index + 1 < end, |s| s.child(field(lab, index + 1, cx))),
        );
    }
    body
}

fn summary(label_text: &str, tint: u32, result: &Ledger, unit: &Unit, width: f32) -> Div {
    row()
        .px_3()
        .gap_2()
        .h(px(29.))
        .flex_none()
        .border_t_1()
        .border_color(rgb(GRID))
        .child(
            label(label_text, 12., tint)
                .w(px(if width >= 860. { 123. } else { 96. }))
                .truncate(),
        )
        .child(cell(unit.cash(result.ending_equity), INK))
        .child(cell(
            percent(Some(result.return_pct)),
            movement(Some(result.return_pct)),
        ))
        .child(cell(decline(result.max_drawdown_pct), DOWN))
        .when(width >= 760., |s| {
            s.child(cell(format!("{:.1}%", result.exposure_pct), MUTED))
        })
        .child(cell(unit.cash(result.fees), MUTED))
        .when(width >= 848., |s| {
            s.child(cell(unit.cash(result.slippage), MUTED))
        })
        .child(
            number(result.trades.len().to_string(), 12., INK)
                .w(px(48.))
                .text_right(),
        )
}

fn col_head(text: &str) -> Div {
    caption(text).flex_1().min_w_0().text_right()
}

fn comparison(out: &Outcome, width: f32) -> Div {
    let r = &out.report;
    let headers = row()
        .h(px(27.))
        .flex_none()
        .px_3()
        .gap_2()
        .bg(rgb(PANEL))
        .child(caption("HISTORICAL").w(px(if width >= 860. { 123. } else { 96. })))
        .child(col_head(&format!("FINAL {}", r.unit.quote())))
        .child(col_head("RETURN"))
        .child(col_head("MAX DD"))
        .when(width >= 760., |s| s.child(col_head("EXPOSURE")))
        .child(col_head("FEES"))
        .when(width >= 848., |s| s.child(col_head("SLIPPAGE")))
        .child(caption("FILLS").w(px(48.)).text_right());
    col()
        .flex_none()
        .child(headers)
        .child(summary(&r.model, COPPER, &r.result, &r.unit, width))
        .child(summary(
            if r.basket.is_some() {
                "Equal wt. hold"
            } else {
                "Buy & hold"
            },
            BLUE,
            &r.buy_and_hold,
            &r.unit,
            width,
        ))
        .when_some(r.named(), |s, n| {
            s.child(summary(&n.instrument, LILAC, &n.result, &r.unit, width))
        })
}

impl Desk {
    pub(in crate::ui) fn lab_panel(
        &self,
        lab: &Lab,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        if let Some(path) = lab.path.as_deref() {
            return bundles::path_panel(path, lab.replace, self.loading, self.error.as_deref(), cx);
        }
        let left = (width * 0.235).clamp(290., 350.);
        let recipes = lab.library.is_some();
        let spot = lab.form.spot.as_ref();
        let basket_state = lab.basket.as_ref();
        let walk = lab.forward.as_ref();
        let issue = walk.and_then(|w| w.input_issue(&lab.form));
        let demo = self.view.demo;
        let title_bar = row()
            .px_3()
            .gap_3()
            .h(px(44.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(
                label(
                    if walk.is_some() {
                        "Walk-forward"
                    } else if basket_state.is_some() {
                        "Basket replay"
                    } else if spot.is_some() {
                        "Spot replay"
                    } else {
                        "Strategy Lab"
                    },
                    15.,
                    INK,
                )
                .font_weight(FontWeight::BOLD),
            )
            .child(rule())
            .child(label(
                if demo {
                    "Synthetic history"
                } else {
                    "Local history"
                },
                12.,
                if demo { COPPER } else { MUTED },
            ))
            .when(
                walk.is_some() || width > 1000. || (!recipes && spot.is_some()),
                |s| {
                    s.child(caption(if walk.is_some() && width <= 1000. {
                        "Fresh cash per fold   /   No compounding"
                    } else if walk.is_some() {
                        "Expanding train   /   Next open   /   Fresh cash per fold"
                    } else if basket_state.is_some() {
                        "Equities only   /   Matched sessions   /   Next open"
                    } else if spot.is_some() {
                        "Daily UTC   /   Fractional lots   /   Next observed open"
                    } else {
                        "Daily   /   End-of-day signal   /   Next observed open"
                    }))
                },
            )
            .child(spacer())
            .when(width >= 1220., |s| {
                s.child(caption(if walk.is_some() {
                    "No compounding"
                } else {
                    "Hypothetical   /   Long or flat"
                }))
            })
            .when(recipes, |s| {
                s.child(button(
                    "builtins",
                    "Built-ins",
                    Action::Lab(LabCommand::Builtins(false)),
                    Tone::Secondary,
                    cx,
                ))
            })
            .when((recipes || walk.is_some()) && lab.outcome.is_some(), |s| {
                s.child(button(
                    "review",
                    if walk.is_some() {
                        "Review grid"
                    } else {
                        "Preview"
                    },
                    Action::Lab(LabCommand::Review),
                    Tone::Secondary,
                    cx,
                ))
            })
            .when(spot.is_some(), |s| {
                s.child(button(
                    "back-to-spot",
                    "Back to Crypto",
                    Action::Lab(LabCommand::BackToSpot),
                    Tone::Secondary,
                    cx,
                ))
            })
            .when(spot.is_none() && !recipes, |s| {
                s.child(button(
                    "swap-basket",
                    if basket_state.is_some() || walk.is_some() {
                        "Single stock"
                    } else {
                        "Basket"
                    },
                    Action::Lab(if basket_state.is_some() || walk.is_some() {
                        LabCommand::Open
                    } else {
                        LabCommand::Basket(BasketCommand::Open)
                    }),
                    Tone::Secondary,
                    cx,
                ))
            })
            .when(
                spot.is_none() && basket_state.is_none() && !recipes && walk.is_none(),
                |s| {
                    s.child(button(
                        "walk-forward",
                        "Walk-forward",
                        Action::Lab(LabCommand::Forward),
                        Tone::Secondary,
                        cx,
                    ))
                },
            )
            .when(
                spot.is_none() && basket_state.is_none() && (!demo || (!recipes && walk.is_none())),
                |s| {
                    s.child(button(
                        "open-recipes",
                        if walk.is_some() {
                            "Open grid…"
                        } else if demo {
                            "Example JSON"
                        } else {
                            "Open JSON…"
                        },
                        Action::Open,
                        Tone::Secondary,
                        cx,
                    ))
                },
            )
            .child(button(
                "run-model",
                if self.loading {
                    "Working…"
                } else if walk.is_some() {
                    "Run folds"
                } else if recipes {
                    "Test recipe"
                } else {
                    "Run   ↵"
                },
                Action::Lab(LabCommand::Run),
                if self.loading || issue.is_some() || walk.is_some_and(|w| w.grid.is_none()) {
                    Tone::Disabled
                } else {
                    Tone::Primary
                },
                cx,
            ));
        let main = if let Some(walk) = walk {
            self.forward_panel(lab, walk, width - left, height, issue.as_deref(), cx)
        } else if let Some(out) = &lab.outcome {
            let r = &out.report;
            let available = width - left;
            let head = row()
                .h(px(39.))
                .flex_none()
                .px_3()
                .gap_2()
                .child(
                    number(&r.instrument, 14., COPPER)
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate(),
                )
                .child(rule())
                .child(label(&r.model, 13., INK).truncate())
                .child(number(
                    format!("{} → {}", r.first_date, r.last_date),
                    11.,
                    MUTED,
                ))
                .child(caption(format!("{} bars", r.bars)))
                .when_some(spot, |s, series| {
                    let missing = match r.unit {
                        Unit::Spot { missing, .. } => missing,
                        _ => 0,
                    };
                    s.child(label(
                        format!("{missing} missing"),
                        11.,
                        if missing > 0 { COPPER } else { QUIET },
                    ))
                    .when(available > 885., |s| {
                        s.child(caption(&series.source).max_w(px(170.)))
                    })
                })
                .child(spacer())
                .child(caption(if basket_state.is_some() {
                    "vs hold"
                } else {
                    "Excess"
                }))
                .child(number(
                    format!("{:+.2} pp", r.excess_return_pp),
                    13.,
                    movement(Some(r.excess_return_pp)),
                ))
                .when_some(r.named().filter(|_| available > 840.), |s, n| {
                    s.child(
                        caption(format!("vs {}", key(&n.instrument)))
                            .max_w(px(110.))
                            .truncate(),
                    )
                    .child(number(
                        format!("{:+.2} pp", n.excess_pp),
                        13.,
                        LILAC,
                    ))
                });
            col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(head)
                .child(comparison(out, available))
                .child(self.equity_plot(lab, out, available, height, cx))
                .child(self.lab_tape(lab, out, available, height, cx))
        } else if let Some(state) = basket_state {
            basket::review(state, self.error.as_deref(), self.loading)
        } else if let Some(library) = &lab.library
            && !self.loading
        {
            bundles::preview(lab, library, width - left, self.error.as_deref(), cx)
        } else {
            let (title, detail, ink) = if self.loading && recipes {
                (
                    "Reading recipe inputs",
                    "Checking the selected history and permissions.",
                    MUTED,
                )
            } else if self.loading {
                (
                    "Replaying history",
                    "Verifying data eligibility and applying the selected costs.",
                    MUTED,
                )
            } else if let Some(error) = &self.error {
                ("Cannot run this experiment", error.as_str(), DOWN)
            } else if spot.is_some() {
                (
                    "Review settlement settings, then run",
                    "Enter cash in the pair’s quote currency, a positive base lot and the number of decimals used for quote settlement (0–8; INR requires 2). Enter only completed daily UTC observations you have rights to simulate. Dates can narrow the currently loaded window. No missing days are invented.",
                    MUTED,
                )
            } else {
                (
                    "Review the inputs, then run",
                    "Select a strategy and enter an NSE or BSE ticker with authorized daily prices. Empty date bounds use all available sessions. A change clears the previous result. No prior history is used for warm-up outside your chosen window.",
                    MUTED,
                )
            };
            let comparison = "The comparison buys and holds using the same dates, sizing and costs. No order is placed. No exchange fees, taxes or corporate actions are inferred.";
            col()
                .flex_1()
                .min_w_0()
                .p_4()
                .gap_3()
                .child(label(title, 15., INK).font_weight(FontWeight::SEMIBOLD))
                .when_some(spot, |s, series| {
                    s.child(
                        number(
                            format!(
                                "{}   /   {} observations   /   {}",
                                series.key(),
                                series.bars.len(),
                                series.source
                            ),
                            12.,
                            COPPER,
                        )
                        .truncate(),
                    )
                })
                .child(paragraph(detail, ink).max_w(px(560.)))
                .child(paragraph(comparison, QUIET).max_w(px(560.)))
        };
        col().flex_1().min_h_0().child(title_bar).child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(if let Some(walk) = walk {
                    forward::controls(lab, walk, left, cx)
                } else if let Some(state) = basket_state {
                    basket::controls(lab, state, left, cx)
                } else {
                    self.lab_controls(lab, left, cx)
                })
                .child(main),
        )
    }

    fn lab_controls(&self, lab: &Lab, width: f32, cx: &Context<Self>) -> Div {
        let n = lab.models.len();
        let recipes = lab.library.is_some();
        let page_size = if recipes {
            bundles::PAGE
        } else {
            MODELS_PER_PAGE
        };
        let columns = if recipes { 1 } else { 2 };
        let start = lab.selected / page_size * page_size;
        let end = (start + page_size).min(n);
        let head = strip(if recipes {
            "JSON recipes"
        } else {
            "Strategies"
        })
        .child(caption(format!("{}–{end} of {n}", start + 1)))
        .child(spacer())
        .when(start > 0, |s| {
            s.child(control(
                "lab-prev-models",
                "←",
                LabCommand::Strategy(start.saturating_sub(page_size)),
                false,
                cx,
            ))
        })
        .when(end < n, |s| {
            s.child(control(
                "lab-next-models",
                "→",
                LabCommand::Strategy(end),
                false,
                cx,
            ))
        });
        let mut selector = col().flex_none().child(head);
        for i in (start..end).step_by(columns) {
            let buttons = (i..(i + columns).min(end)).map(|at| {
                let active = at == lab.selected;
                row()
                    .id(("lab-model", at))
                    .h(px(29.))
                    .px_3()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .border_b_1()
                    .border_r_1()
                    .border_color(rgb(GRID))
                    .when(active, |s| s.bg(rgb(FOCUS)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(
                        cx.listener(move |d, _, _, cx| d.lab_command(LabCommand::Strategy(at), cx)),
                    )
                    .child(number(format!("{:02}", at + 1), 10., QUIET))
                    .when_some(lab.library.as_ref(), |s, library| {
                        s.child(
                            number(&library.bundle.strategies[at].id, 11., MUTED)
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                    })
                    .child(
                        label(
                            title(lab.models[at]),
                            12.,
                            if active { COPPER } else { INK },
                        )
                        .truncate(),
                    )
            });
            selector = selector.child(row().flex_none().children(buttons));
        }
        let spot = lab.form.spot.as_ref();
        let position = row()
            .px_3()
            .gap_1()
            .flex_none()
            .child(field(lab, 0, cx))
            .when(spot.is_none(), |s| {
                s.child(control(
                    "lab-prior-symbol",
                    "←",
                    LabCommand::Symbol(true),
                    false,
                    cx,
                ))
                .child(control(
                    "lab-next-symbol",
                    "→",
                    LabCommand::Symbol(false),
                    false,
                    cx,
                ))
            });
        let minimum = lab
            .form
            .strategy()
            .ok()
            .and_then(|strategy| strategy.minimum_bars().ok());
        let params = strip(if recipes {
            "Recipe · locked"
        } else {
            "Parameters"
        })
        .child(spacer())
        .when_some(minimum, |s, count| {
            s.child(caption(format!("Min. {count} bars")))
        });
        let mut inputs = col()
            .id("lab-scroll")
            .track_scroll(&lab.scroll)
            .size_full()
            .overflow_y_scroll()
            .child(selector)
            .child(
                strip(if spot.is_some() {
                    "Daily spot · UTC"
                } else {
                    "Daily history"
                })
                .child(spacer())
                .child(control(
                    "reset-dates",
                    if spot.is_some() {
                        "Loaded dates"
                    } else {
                        "All dates"
                    },
                    LabCommand::ResetDates,
                    false,
                    cx,
                )),
            )
            .child(position.pt_2())
            .child(pairs(lab, 1, 3, cx))
            .child(params);
        let params_start = lab.form.settings();
        if lab.form.fields.len() > params_start {
            inputs = inputs.child(pairs(lab, params_start, lab.form.fields.len(), cx));
        } else {
            inputs = inputs.child(caption("No indicator parameters.").p_3());
        }
        let assumptions = if spot.is_some() {
            "Assumed base lot and quote precision. No FX. Final positions are marked at the last close."
        } else {
            "Whole shares. Costs apply per fill. Open positions use the final close."
        };
        inputs = inputs
            .child(
                strip("Capital & costs")
                    .child(spacer())
                    .child(caption("100 bp = 1%")),
            )
            .child(pairs(lab, 3, params_start, cx))
            .child(paragraph(assumptions, QUIET).px_3().pb_3().flex_none());
        col()
            .w(px(width))
            .flex_none()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(inputs)
    }

    fn lab_tape(
        &self,
        lab: &Lab,
        out: &Outcome,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let r = &out.report.result;
        let unit = &out.report.unit;
        if let Some(state) = &lab.basket
            && state.tape != BasketTape::Ledger
        {
            return basket::bottom(lab, state, out, width, height, cx);
        }
        if let Some(walk) = &lab.forward
            && walk.ranks
            && let Some(fold) = walk.current()
        {
            return forward::ranks(walk, fold, width, cx);
        }
        let daily = lab.daily;
        let base = if lab.basket.is_some() && !daily {
            "SHARES".into()
        } else {
            unit.base().to_ascii_uppercase()
        };
        let ticker_width = if width < 800. { 90. } else { 138. };
        let named = out.report.named().filter(|_| width >= 820.);
        let n = if daily {
            r.equity.len()
        } else {
            r.trades.len()
        };
        let page = lab.tape_range(out);
        let (start, end) = (page.start, page.end);
        let heading = row()
            .h(px(32.))
            .px_2()
            .gap_2()
            .bg(rgb(STRIP))
            .flex_none()
            .child(if let Some(state) = &lab.basket {
                basket::tabs(state, daily, cx)
            } else if let Some(walk) = &lab.forward {
                forward::tabs(walk, daily, cx)
            } else {
                row()
                    .gap_2()
                    .child(control(
                        "lab-fills",
                        "Fills",
                        LabCommand::Tape(false),
                        !daily,
                        cx,
                    ))
                    .child(control(
                        "lab-marks",
                        "Daily marks",
                        LabCommand::Tape(true),
                        daily,
                        cx,
                    ))
            })
            .child(spacer())
            .when(start > 0, |s| {
                s.child(control("lab-back", "←", LabCommand::Page(true), false, cx))
            })
            .child(caption(if n == 0 {
                "0 fills".into()
            } else {
                format!("{}–{end} of {n}", start + 1)
            }))
            .when(end < n, |s| {
                s.child(control(
                    "lab-forward",
                    "→",
                    LabCommand::Page(false),
                    false,
                    cx,
                ))
            });
        let mut body = col().flex_none().child(heading);
        if n == 0 {
            let message = "No fills in this window. Check the signal rules, available capital and minimum history.";
            body = body.child(paragraph(message, MUTED).px_3().py_2());
        } else {
            let mut heads = row()
                .h(px(24.))
                .px_3()
                .gap_2()
                .flex_none()
                .bg(rgb(PANEL))
                .child(caption(if daily { "DATE" } else { "SIGNAL" }).w(px(94.)));
            if !daily {
                heads = heads
                    .child(caption("FILL DATE").w(px(94.)))
                    .when(lab.basket.is_some(), |s| {
                        s.child(caption("STOCK").w(px(ticker_width)))
                    })
                    .child(caption("SIDE").w(px(48.)));
            }
            heads = heads.children(
                if daily && named.is_some() {
                    vec![base.as_str(), "CASH", "EQUITY", "HOLD", "NAMED", "DRAWDOWN"]
                } else if daily {
                    vec![base.as_str(), "CASH", "EQUITY", "HOLD", "DRAWDOWN"]
                } else {
                    vec![base.as_str(), "OPEN", "FILL", "FEE"]
                }
                .into_iter()
                .map(col_head),
            );
            body = body.child(heads);
            for i in start..end {
                let at = if daily { i } else { out.fills[i] };
                let active = at == lab.cursor && (daily || lab.fill_index.is_none_or(|ix| ix == i));
                let mut line = row()
                    .id(("lab-row", i))
                    .h(px(if height < 740. { 22. } else { 25. }))
                    .px_3()
                    .gap_2()
                    .cursor_pointer()
                    .border_b_1()
                    .border_color(rgb(GRID))
                    .when(active, |s| s.bg(rgb(FOCUS)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.lab_command(
                            if daily {
                                LabCommand::Observation(at)
                            } else {
                                LabCommand::Fill(i)
                            },
                            cx,
                        )
                    }));
                if daily {
                    let point = &r.equity[i];
                    line = line
                        .child(number(&point.date, 11., MUTED).w(px(94.)))
                        .child(cell(unit.quantity(point.quantity), INK))
                        .child(cell(unit.cash(point.cash), MUTED))
                        .child(cell(unit.cash(point.equity), COPPER))
                        .child(cell(
                            unit.cash(out.report.buy_and_hold.equity[i].equity),
                            BLUE,
                        ))
                        .when_some(named, |s, n| {
                            s.child(cell(unit.cash(n.result.equity[i].equity), LILAC))
                        })
                        .child(cell(decline(out.drawdown[i]), DOWN));
                } else {
                    let t = &r.trades[i];
                    line = line
                        .child(number(&t.signal_date, 11., MUTED).w(px(94.)))
                        .child(number(&t.date, 11., INK).w(px(94.)))
                        .when_some(t.instrument.as_ref(), |s, key| {
                            s.child(number(key, 11., INK).w(px(ticker_width)).truncate())
                        })
                        .child(
                            label(
                                if t.side == Side::Buy { "BUY" } else { "SELL" },
                                11.,
                                if t.side == Side::Buy { UP } else { DOWN },
                            )
                            .w(px(48.)),
                        )
                        .child(cell(unit.quantity(t.quantity), INK))
                        .child(cell(unit.price(t.open), MUTED))
                        .child(cell(unit.price(t.fill), INK))
                        .child(cell(unit.cash(t.fee), MUTED));
                }
                body = body.child(line);
            }
        }
        let Some(stats) = &r.round_trips else {
            let Some(details) = &out.report.basket else {
                return body;
            };
            return body.child(
                row()
                    .h(px(33.))
                    .gap_3()
                    .px_3()
                    .border_t_1()
                    .border_color(rgb(EDGE))
                    .child(caption(format!(
                        "{} stocks   /   {} signals   /   {} skipped",
                        details.universe.len(),
                        details.decisions.len(),
                        r.skipped_entries
                    )))
                    .child(caption(format!("First open {}", details.first_execution)))
                    .child(spacer())
                    .when(width > 760., |s| {
                        s.child(caption(format!("Turnover {} INR", unit.cash(r.turnover))))
                    })
                    .child(caption(format!("Open: {} positions", r.ending_quantity))),
            );
        };
        let pending = stats
            .pending
            .map_or("None", |s| if s == Side::Buy { "Buy" } else { "Sell" });
        body.child(
            row()
                .h(px(33.))
                .gap_3()
                .px_3()
                .border_t_1()
                .border_color(rgb(EDGE))
                .child(caption(format!(
                    "{} closed   /   {} profitable",
                    stats.closed, stats.winning
                )))
                .child(caption(format!("{} skipped", r.skipped_entries)))
                .child(spacer())
                .when(width > 760., |s| {
                    s.child(caption(format!(
                        "Turnover {} {}",
                        unit.cash(r.turnover),
                        unit.quote()
                    )))
                })
                .child(caption(format!(
                    "Open: {} {}",
                    unit.quantity(r.ending_quantity),
                    unit.base()
                )))
                .child(caption(format!("Pending: {pending}"))),
        )
    }
}
