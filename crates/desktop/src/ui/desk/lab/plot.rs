use super::*;
use gpui::{Bounds, PathBuilder, canvas, fill, point, size};
use std::sync::Arc;

fn nearest(x: f32, hit: &chart::Hit, n: usize) -> Option<usize> {
    let (origin, width) = hit.get();
    if width <= 0. || n == 0 {
        return None;
    }
    Some((((x - origin) / width).clamp(0., 1.) * (n - 1) as f32).round() as usize)
}

fn curves(out: Arc<Outcome>, selected: usize, hit: chart::Hit) -> impl IntoElement {
    canvas(
        move |bounds, _, _| hit.set((bounds.origin.x.into(), bounds.size.width.into())),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            if width < 3. || height < 60. {
                return;
            }
            let n = out.report.bars;
            let upper = height * 0.70;
            let y0 = 9.;
            let y1 = upper - 9.;
            let y2 = upper + 10.;
            let y3 = height - 9.;
            let gain = &out.report.result;
            let hold = &out.report.buy_and_hold;
            let x = |i: usize| 1. + (width - 2.) * i as f32 / (n - 1).max(1) as f32;
            let equity = |value: u128| {
                if out.low == out.high {
                    (y0 + y1) * 0.5
                } else {
                    y0 + (y1 - y0)
                        * ((out.high - value) as f64 / (out.high - out.low) as f64) as f32
                }
            };
            let dd = |value: f64| {
                if gain.max_drawdown_pct == 0. {
                    y2
                } else {
                    y2 + (y3 - y2) * (value / gain.max_drawdown_pct) as f32
                }
            };
            let pt = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let rect = |win: &mut Window, x: f32, y: f32, w: f32, h: f32, ink: u32| {
                win.paint_quad(fill(Bounds::new(pt(x, y), size(px(w), px(h))), rgb(ink)))
            };
            rect(window, 0., upper, width, height - upper, 0x101720);
            for i in 0..5 {
                rect(window, 0., y0 + (y1 - y0) * i as f32 / 4., width, 1., GRID);
            }
            for y in [y2, y3] {
                rect(window, 0., y, width, 1., GRID);
            }
            for i in 0..7 {
                rect(window, (width - 1.) * i as f32 / 6., y0, 1., y3 - y0, GRID);
            }
            let mut curve = PathBuilder::stroke(px(1.9));
            let mut benchmark = PathBuilder::stroke(px(1.45));
            let named = out.report.named();
            let mut reference = PathBuilder::stroke(px(1.35));
            let mut drawdown = PathBuilder::stroke(px(1.4));
            let mut loss = PathBuilder::fill();
            let mut prior_x = 1.;
            let mut gap_index = 0;
            for &i in &out.path {
                let x = x(i);
                let strategy = pt(x, equity(gain.equity[i].equity));
                let passive = pt(x, equity(hold.equity[i].equity));
                let down = pt(x, dd(out.drawdown[i]));
                let after = out.gaps.partition_point(|&at| at <= i);
                if i == 0 || after != gap_index {
                    // A drawing bucket can span a missing run. Break every
                    // affected line rather than imply a continuous price.
                    if i > 0 {
                        loss.line_to(pt(prior_x, y2));
                        loss.close();
                        rect(window, (prior_x + x) / 2., y0, 1., y3 - y0, 0x8c6538);
                    }
                    gap_index = after;
                    loss.move_to(pt(x, y2));
                    curve.move_to(strategy);
                    benchmark.move_to(passive);
                    if let Some(n) = named {
                        reference.move_to(pt(x, equity(n.result.equity[i].equity)));
                    }
                    drawdown.move_to(down);
                } else {
                    curve.line_to(strategy);
                    benchmark.line_to(passive);
                    if let Some(n) = named {
                        reference.line_to(pt(x, equity(n.result.equity[i].equity)));
                    }
                    drawdown.line_to(down);
                }
                loss.line_to(down);
                prior_x = x;
            }
            // A one-session holdout has no later point. Extending its fill
            // to the far edge would imply an unobserved drawdown recovery.
            loss.line_to(pt(prior_x, y2));
            loss.close();
            if let Ok(area) = loss.build() {
                window.paint_path(area, gpui::rgba(0xb4435038));
            }
            if named.is_some()
                && let Ok(p) = reference.build()
            {
                window.paint_path(p, rgb(LILAC));
            }
            for (shape, color) in [(benchmark, BLUE), (curve, COPPER), (drawdown, DOWN)] {
                if let Ok(path) = shape.build() {
                    window.paint_path(path, rgb(color));
                }
            }
            if out.fills.len() <= 150 {
                // A rebalance may both sell and buy on the same open. Draw
                // both sides instead of hiding the first behind the last.
                let mut offset = 0;
                for group in out.fills.chunk_by(|a, b| a == b) {
                    let index = group[0];
                    let trades = &gain.trades[offset..offset + group.len()];
                    offset += group.len();
                    let buy = trades.iter().any(|t| t.side == Side::Buy);
                    let sell = trades.iter().any(|t| t.side == Side::Sell);
                    let y = equity(gain.equity[index].equity) - 2.5;
                    if buy && sell {
                        rect(window, x(index) - 3., y, 3., 5., DOWN);
                        rect(window, x(index), y, 3., 5., UP);
                    } else {
                        rect(
                            window,
                            x(index) - 2.5,
                            y,
                            5.,
                            5.,
                            if buy { UP } else { DOWN },
                        );
                    }
                }
            }
            let probe = x(selected);
            rect(window, probe, y0, 1., y3 - y0, 0x807463);
            if let Some(n) = named {
                rect(
                    window,
                    probe - 3.,
                    equity(n.result.equity[selected].equity) - 3.,
                    6.,
                    6.,
                    LILAC,
                );
            }
            for (value, ink) in [
                (equity(hold.equity[selected].equity), BLUE),
                (equity(gain.equity[selected].equity), COPPER),
                (dd(out.drawdown[selected]), DOWN),
            ] {
                rect(window, probe - 3., value - 3., 6., 6., ink);
            }
        },
    )
    .size_full()
}

impl Desk {
    pub(super) fn equity_plot(
        &self,
        lab: &Lab,
        out: &Arc<Outcome>,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let report = &out.report;
        let n = report.bars;
        let at = lab.hover.unwrap_or(lab.cursor).min(n - 1);
        let mark = &report.result.equity[at];
        let passive = &report.buy_and_hold.equity[at];
        let unit = &report.unit;
        let strip = strip(&format!("Equity  /  {}", unit.quote()))
            .child(number(&mark.date, 11., INK))
            .child(spacer())
            .child(number(format!("Model {}", unit.cash(mark.equity)), 12., COPPER).truncate())
            .child(
                number(
                    format!(
                        "{} {}",
                        if report.basket.is_some() {
                            "Eq hold"
                        } else {
                            "Hold"
                        },
                        unit.cash(passive.equity)
                    ),
                    12.,
                    BLUE,
                )
                .truncate(),
            )
            .when_some(report.named(), |s, n| {
                s.child(
                    number(
                        format!(
                            "{} {}",
                            key(&n.instrument),
                            unit.cash(n.result.equity[at].equity)
                        ),
                        12.,
                        LILAC,
                    )
                    .truncate(),
                )
            })
            .child(rule())
            .child(number(
                format!("DD {}", decline(out.drawdown[at])),
                12.,
                DOWN,
            ))
            .when(
                width
                    >= if report.named().is_some() {
                        1010.
                    } else {
                        885.
                    },
                |s| {
                    s.child(rule())
                        .child(caption(format!(
                            "{} {}",
                            unit.quantity(mark.quantity),
                            unit.base()
                        )))
                        .child(caption(format!("Cash {}", unit.cash(mark.cash))))
                },
            );
        let axis = col()
            .w(px(102.))
            .pl_2()
            .flex_none()
            .child(
                col().h(relative(0.70)).justify_between().children(
                    (0..5)
                        .step_by(if height < 680. { 2 } else { 1 })
                        .map(|i| number(unit.tick(out.low, out.high, i), 11., MUTED).truncate()),
                ),
            )
            .child(
                col()
                    .flex_1()
                    .justify_between()
                    .child(caption("0%"))
                    .when(height >= 680., |s| s.child(caption("Drawdown")))
                    .child(number(decline(report.result.max_drawdown_pct), 11., DOWN)),
            );
        let count = n.min(if width < 820. { 4 } else { 7 });
        let dates = row()
            .flex_none()
            .h(px(27.))
            .mr(px(102.))
            .justify_between()
            .children((0..count).map(|i| {
                let ix = i * (n - 1) / (count - 1).max(1);
                number(date(&report.result.equity[ix].date, true), 11., QUIET)
            }));
        let graph = div()
            .id("lab-curves")
            .h_full()
            .min_w_0()
            .flex_1()
            .cursor(CursorStyle::Crosshair)
            .on_mouse_move(cx.listener(move |d, event: &gpui::MouseMoveEvent, _, cx| {
                let at = nearest(event.position.x.into(), &d.hit, n);
                if let Some(Pane::Lab(lab)) = &mut d.pane
                    && lab.hover != at
                {
                    lab.hover = at;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |d, event: &gpui::MouseDownEvent, _, cx| {
                    if let Some(index) = nearest(event.position.x.into(), &d.hit, n) {
                        d.lab_command(LabCommand::Observation(index), cx);
                    }
                }),
            )
            .on_hover(cx.listener(|d, inside: &bool, _, cx| {
                if !inside
                    && let Some(Pane::Lab(lab)) = &mut d.pane
                    && lab.hover.take().is_some()
                {
                    cx.notify();
                }
            }))
            .child(curves(out.clone(), at, self.hit.clone()));
        col().flex_1().min_h_0().child(strip).child(
            col()
                .px_3()
                .pt_1()
                .flex_1()
                .min_h_0()
                .child(div().flex().flex_1().min_h_0().child(graph).child(axis))
                .child(dates),
        )
    }
}
