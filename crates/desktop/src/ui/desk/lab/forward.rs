//! Independent validation accounts. The selected fold alone drives the
//! linked equity plot, fills and marks; in-sample ranks are a separate table.
use super::*;
use crate::lab::{
    Form,
    forward::{FOLDS, Fold, ROWS, Study, Walk},
};
use artha_analytics::strategies::{Recipe, walk_forward::Window as Period};

fn span(w: &Period) -> String {
    format!("{} → {}  ·  {}", w.first_date, w.last_date, w.bars)
}

fn params(recipe: &Recipe) -> String {
    let form = Form::new("", recipe.strategy);
    form.fields[form.settings()..]
        .iter()
        .map(|f| format!("{} {}", f.label.replace(" · bp", " (bp)"), f.value))
        .collect::<Vec<_>>()
        .join("   /   ")
}

fn fold_list(walk: &Walk, study: &Study, cx: &Context<Desk>) -> Div {
    let n = study.folds.len();
    let start = walk.selected / FOLDS * FOLDS;
    let end = n.min(start + FOLDS);
    let head = strip("Holdouts")
        .child(caption(format!("{}–{end} of {n}", start + 1)))
        .child(spacer())
        .when(start > 0, |s| {
            s.child(control(
                "fold-prev",
                "←",
                LabCommand::Fold(start - 1),
                false,
                cx,
            ))
        })
        .when(end < n, |s| {
            s.child(control("fold-next", "→", LabCommand::Fold(end), false, cx))
        });
    let mut list = col().flex_none().child(head).child(
        row()
            .px_3()
            .h(px(23.))
            .gap_2()
            .child(caption("SELECTED").flex_1())
            .child(caption("MODEL").w(px(67.)).text_right())
            .child(caption("HOLD").w(px(67.)).text_right()),
    );
    for (i, fold) in study.folds.iter().enumerate().take(end).skip(start) {
        let r = &fold.outcome.report;
        let active = walk.selected == i;
        let item = col()
            .id(("holdout", i))
            .px_3()
            .py_1()
            .gap_1()
            .flex_none()
            .border_b_1()
            .border_color(rgb(GRID))
            .when(active, |s| s.bg(rgb(FOCUS)))
            .hover(|s| s.bg(rgb(HOVER)))
            .cursor_pointer()
            .on_click(cx.listener(move |desk, _, _, cx| desk.lab_command(LabCommand::Fold(i), cx)))
            .child(
                row()
                    .gap_2()
                    .child(
                        number(
                            format!("{:02}  {}", i + 1, fold.winner),
                            12.,
                            if active { COPPER } else { INK },
                        )
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                    )
                    .child(
                        number(
                            percent(Some(r.result.return_pct)),
                            12.,
                            movement(Some(r.result.return_pct)),
                        )
                        .w(px(67.))
                        .text_right(),
                    )
                    .child(
                        number(percent(Some(r.buy_and_hold.return_pct)), 12., BLUE)
                            .w(px(67.))
                            .text_right(),
                    ),
            )
            .child(number(
                span(&fold.validation),
                11.,
                if active { INK } else { QUIET },
            ));
        list = list.child(item);
    }
    let m = &study.summary;
    let mean = row()
        .px_3()
        .h(px(29.))
        .gap_2()
        .bg(rgb(STRIP))
        .child(label("Mean", 12., INK).flex_1())
        .child(
            number(
                percent(Some(m.mean_return_pct)),
                12.,
                movement(Some(m.mean_return_pct)),
            )
            .w(px(67.))
            .text_right(),
        )
        .child(
            number(percent(Some(m.mean_buy_and_hold_return_pct)), 12., BLUE)
                .w(px(67.))
                .text_right(),
        );
    list.child(mean)
        .child(
            row()
                .px_3()
                .h(px(28.))
                .gap_2()
                .child(caption("Mean excess"))
                .child(number(
                    format!("{:+.2} pp", m.mean_excess_return_pp),
                    12.,
                    movement(Some(m.mean_excess_return_pp)),
                ))
                .child(spacer())
                .child(caption("Worst DD"))
                .child(number(decline(m.worst_fold_drawdown_pct), 12., DOWN)),
        )
        .child(
            label(
                format!(
                    "{} scored sessions   /   {} of {n} beat hold",
                    m.validation_bars, m.outperforming_folds
                ),
                12.,
                MUTED,
            )
            .px_3(),
        )
        .child(
            caption(format!(
                "{} fills   /   {} folds long   /   {} pending",
                m.fills, m.folds_ending_long, m.folds_ending_pending
            ))
            .px_3()
            .py_1(),
        )
}

pub(super) fn controls(lab: &Lab, walk: &Walk, width: f32, cx: &Context<Desk>) -> Div {
    let settings = col()
        .id("walk-settings")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&lab.scroll)
        .child(strip("Stock  /  IST").child(spacer()).child(control(
            "walk-reset",
            "All dates",
            LabCommand::ResetDates,
            false,
            cx,
        )))
        .child(
            row()
                .flex_none()
                .px_3()
                .pt_2()
                .gap_2()
                .child(field(lab, 0, cx))
                .child(control(
                    "walk-prev",
                    "←",
                    LabCommand::Symbol(true),
                    false,
                    cx,
                ))
                .child(control(
                    "walk-next",
                    "→",
                    LabCommand::Symbol(false),
                    false,
                    cx,
                )),
        )
        .child(pairs(lab, 1, 3, cx))
        .child(
            row()
                .flex_none()
                .px_3()
                .pb_2()
                .gap_2()
                .child(field(lab, 7, cx))
                .child(field(lab, 8, cx))
                .child(field(lab, 9, cx)),
        )
        .child(
            caption("Observed sessions   /   Step ≥ validation")
                .px_3()
                .pb_2()
                .flex_none(),
        )
        .when_some(walk.grid.as_ref(), |s, grid| {
            let first = &grid.strategies[0];
            let c = first.config;
            s.child(
                strip("Fixed grid")
                    .child(caption(&grid.id))
                    .child(spacer())
                    .child(caption(format!("{} settings", grid.strategies.len()))),
            )
            .when(walk.plan(&lab.form).is_ok(), |s| {
                s.child(
                    col()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .gap_1()
                        .child(
                            row()
                                .gap_2()
                                .child(label(title(first.strategy), 12., INK).truncate())
                                .child(spacer())
                                .child(number(
                                    format!("INR {}", format_inr(c.initial_cash_paise)),
                                    12.,
                                    COPPER,
                                )),
                        )
                        .child(caption(format!(
                            "Size {} bp   /   Fee {} bp   /   Slip {} bp",
                            c.allocation_bps, c.fee_bps, c.slippage_bps
                        ))),
                )
            })
        })
        .when_some(walk.study.as_ref(), |s, study| {
            s.child(fold_list(walk, study, cx))
        })
        .child(
            paragraph(
                "Each holdout starts flat with fresh cash. Means are arithmetic, never compounded.",
                MUTED,
            )
            .flex_none()
            .p_3(),
        );
    col()
        .w(px(width))
        .flex_none()
        .bg(rgb(PANEL))
        .border_r_1()
        .border_color(rgb(EDGE))
        .child(settings)
}

fn review(walk: &Walk, demo: bool, loading: bool, error: Option<&str>) -> Div {
    let source = if demo {
        "Synthetic demo uses three fixed momentum settings. Switch to local data to choose a different grid."
    } else {
        "Open grid previews a local version 1 JSON recipe bundle without running it. Choose 2–12 distinct settings of one stock strategy with identical cash, allocation, fees and slippage."
    };
    let status = if loading {
        "Preparing walk-forward study…"
    } else if error.is_some() {
        "Cannot run these folds"
    } else if walk.grid.is_none() {
        "Choose a local parameter grid"
    } else {
        "Review the grid, then run folds"
    };
    let instructions = col().flex_none().p_4().gap_2()
        .child(label(status, 16., INK).font_weight(FontWeight::SEMIBOLD))
        .when_some(error, |s, issue| s.child(paragraph(issue, DOWN)))
        .child(paragraph(source, MUTED).max_w(px(710.)))
        .child(paragraph("Train on past sessions only. Rank by net ending INR, breaking ties by candidate ID. Test the winner and buy & hold on the next complete block, using next-open fills. At least two disjoint holdouts are required.", MUTED).max_w(px(710.)))
        .child(paragraph("Enter dates as YYYY-MM-DD or leave both blank. Only authorized observed stock history is eligible. No orders are sent. JSON cannot load executable code.", QUIET).max_w(px(710.)));
    let content = col()
        .id("walk-review")
        .size_full()
        .overflow_y_scroll()
        .child(instructions)
        .when_some(walk.grid.as_ref(), |s, grid| {
            s.child(strip("Candidates").child(caption(&grid.id)))
                .children(grid.strategies.iter().map(|recipe| {
                    let c = recipe.config;
                    col()
                        .flex_none()
                        .gap_1()
                        .px_3()
                        .py_2()
                        .border_b_1()
                        .border_color(rgb(GRID))
                        .child(
                            row()
                                .gap_3()
                                .child(number(&recipe.id, 12., COPPER))
                                .child(label(title(recipe.strategy), 12., INK)),
                        )
                        .child(paragraph(params(recipe), MUTED))
                        .child(paragraph(
                            format!(
                                "INR {}   /   {} bp allocated   /   {} bp fee   /   {} bp slippage",
                                format_inr(c.initial_cash_paise),
                                c.allocation_bps,
                                c.fee_bps,
                                c.slippage_bps
                            ),
                            QUIET,
                        ))
                }))
        });
    col().flex_1().min_w_0().min_h_0().child(content)
}

impl Desk {
    pub(super) fn forward_panel(
        &self,
        lab: &Lab,
        walk: &Walk,
        width: f32,
        height: f32,
        issue: Option<&str>,
        cx: &Context<Self>,
    ) -> Div {
        let (Some(study), Some(fold)) = (&walk.study, walk.current()) else {
            return review(
                walk,
                self.view.demo,
                self.loading,
                self.error.as_deref().or(issue),
            );
        };
        let out = &fold.outcome;
        let r = &out.report;
        let header = row()
            .h(px(31.))
            .flex_none()
            .px_3()
            .gap_2()
            .child(number(&r.instrument, 13., COPPER))
            .child(rule())
            .child(label(
                format!("Fold {} / {}", walk.selected + 1, study.folds.len()),
                12.,
                INK,
            ))
            .child(caption("Selected"))
            .child(number(&fold.winner, 13., COPPER).truncate())
            .child(spacer())
            .child(caption("Excess"))
            .child(number(
                format!("{:+.2} pp", r.excess_return_pp),
                13.,
                movement(Some(r.excess_return_pp)),
            ));
        let dates = row()
            .h(px(23.))
            .flex_none()
            .px_3()
            .gap_2()
            .child(caption("TRAIN"))
            .child(number(span(&fold.training), 11., MUTED))
            .child(rule())
            .child(caption("HOLDOUT"))
            .child(number(span(&fold.validation), 11., INK))
            .when(width >= 850., |s| {
                s.child(spacer())
                    .child(caption("Observed sessions  /  IST"))
            });
        let skipped = row()
            .flex_none()
            .h(px(22.))
            .px_3()
            .gap_3()
            .when_some(fold.gap.as_ref(), |s, gap| {
                s.child(number(format!("Train only  {}", span(gap)), 11., COPPER))
            })
            .when_some(study.tail.as_ref(), |s, tail| {
                s.child(number(
                    format!("Unscored tail  {}", span(tail)),
                    11.,
                    COPPER,
                ))
            });
        col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(header)
            .child(dates)
            .when(fold.gap.is_some() || study.tail.is_some(), |s| {
                s.child(skipped)
            })
            .child(comparison(out, width))
            .child(self.equity_plot(lab, out, width, height, cx))
            .child(self.lab_tape(lab, out, width, height, cx))
    }
}

pub(super) fn tabs(walk: &Walk, daily: bool, cx: &Context<Desk>) -> Div {
    row()
        .gap_2()
        .child(control(
            "lab-ranks",
            "Training ranks",
            LabCommand::Ranks,
            walk.ranks,
            cx,
        ))
        .child(control(
            "lab-fills",
            "Fills",
            LabCommand::Tape(false),
            !walk.ranks && !daily,
            cx,
        ))
        .child(control(
            "lab-marks",
            "Daily marks",
            LabCommand::Tape(true),
            !walk.ranks && daily,
            cx,
        ))
}

pub(super) fn ranks(walk: &Walk, fold: &Fold, width: f32, cx: &Context<Desk>) -> Div {
    let n = fold.scores.len();
    let start = walk.page * ROWS;
    let end = n.min(start + ROWS);
    let wide = width >= 910.;
    let heading = row()
        .h(px(32.))
        .px_2()
        .gap_2()
        .bg(rgb(STRIP))
        .flex_none()
        .child(tabs(walk, false, cx))
        .child(spacer())
        .when(width > 710., |s| {
            s.child(caption("By ending INR, then candidate ID"))
        })
        .when(start > 0, |s| {
            s.child(control(
                "ranks-back",
                "←",
                LabCommand::Page(true),
                false,
                cx,
            ))
        })
        .child(caption(format!("{}–{end} of {n}", start + 1)))
        .when(end < n, |s| {
            s.child(control(
                "ranks-next",
                "→",
                LabCommand::Page(false),
                false,
                cx,
            ))
        });
    let headers = row()
        .h(px(24.))
        .px_3()
        .gap_2()
        .bg(rgb(PANEL))
        .child(caption("CANDIDATE").w(px(116.)))
        .when(wide, |s| s.child(caption("PARAMETERS").w(px(247.))))
        .child(col_head("FINAL INR"))
        .child(col_head("RETURN"))
        .child(col_head("MAX DD"))
        .child(col_head("FEES"))
        .when(width > 760., |s| s.child(col_head("SLIPPAGE")))
        .child(caption("FILLS").w(px(48.)).text_right());
    let mut body = col().flex_none().child(heading).child(headers);
    for (i, score) in fold.scores.iter().enumerate().take(end).skip(start) {
        let ink = if i == 0 { COPPER } else { INK };
        let line = row()
            .h(px(26.))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(rgb(GRID))
            .when(i == 0, |s| s.bg(rgb(FOCUS)))
            .child(
                number(format!("{:02}  {}", i + 1, score.recipe_id), 12., ink)
                    .w(px(116.))
                    .truncate(),
            )
            .when(wide, |s| {
                let entry = walk
                    .grid
                    .as_ref()
                    .and_then(|grid| grid.strategies.iter().find(|r| r.id == score.recipe_id));
                s.child(
                    label(entry.map_or_else(String::new, params), 11., MUTED)
                        .w(px(247.))
                        .truncate(),
                )
            })
            .child(cell(format_inr(score.ending_equity_paise), ink))
            .child(cell(
                percent(Some(score.return_pct)),
                movement(Some(score.return_pct)),
            ))
            .child(cell(decline(score.max_drawdown_pct), DOWN))
            .child(cell(format_inr(score.fees_paise), MUTED))
            .when(width > 760., |s| {
                s.child(cell(format_inr(score.slippage_paise), MUTED))
            })
            .child(
                number(score.fills.to_string(), 12., INK)
                    .w(px(48.))
                    .text_right(),
            );
        body = body.child(line);
    }
    let r = &fold.outcome.report.result;
    let pending = r.round_trips.as_ref().and_then(|s| s.pending);
    let status = match pending {
        Some(Side::Buy) => "Buy unfilled",
        Some(Side::Sell) => "Sell unfilled",
        None => "None",
    };
    body.child(
        row()
            .h(px(31.))
            .gap_2()
            .px_3()
            .child(caption("Holdout close"))
            .child(number(&fold.validation.last_date, 11., INK))
            .child(caption(format!("{} shares marked", r.ending_quantity)))
            .when(width < 848., |s| {
                s.child(caption(format!(
                    "Slip INR {}",
                    fold.outcome.report.unit.cash(r.slippage)
                )))
            })
            .when(width > 760., |s| {
                s.child(caption(format!("{} skipped", r.skipped_entries)))
            })
            .child(spacer())
            .child(caption("Pending"))
            .child(label(
                status,
                12.,
                if pending.is_some() { COPPER } else { MUTED },
            )),
    )
}
