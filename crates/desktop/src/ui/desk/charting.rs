use super::*;
use gpui::{Bounds, PathBuilder, canvas, fill, point, size};

impl Desk {
    pub(super) fn price_pane(
        &self,
        plot: &Plot,
        offset: usize,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let mut controls = strip("Price  /  Daily")
            .child(spacer())
            .when(width >= 700., |s| s.child(caption("Sessions")));
        for (index, title) in ["5", "20", "60", "250"].into_iter().enumerate() {
            controls = controls.child(tiny(
                title,
                title,
                Action::Range(index),
                self.range == index,
                cx,
            ));
        }
        let controls = controls
            .child(rule())
            .child(tiny(
                "price-candles",
                "Candles",
                Action::Candles(true),
                self.candles,
                cx,
            ))
            .child(tiny(
                "price-line",
                "Line",
                Action::Candles(false),
                !self.candles,
                cx,
            ))
            .child(
                row()
                    .id("expand-price")
                    .cursor_pointer()
                    .px_1()
                    .h_full()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.controls.expanded = true;
                        cx.notify()
                    }))
                    .child(label("Expand", 12., BLUE)),
            );
        let local = &self.data.indicators[plot.start + offset];
        let ma = local
            .sma_20_paise
            .map_or_else(|| "—".into(), |p| format_inr(p.round() as i64));
        let periods = plot.bars().len() - 1;
        let context = row()
            .gap_2()
            .h(px(23.))
            .flex_none()
            .child(number(format!("SMA 20  {ma}"), 11., MA))
            .child(spacer())
            .child(caption("High"))
            .child(number(format_inr(plot.high), 11., INK))
            .child(caption("Low"))
            .child(number(format_inr(plot.low), 11., INK))
            .child(rule())
            .child(caption(format!("{periods} sessions")))
            .child(number(percent(plot.change), 12., movement(plot.change)));
        col()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(controls)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .pt_1()
                    .child(self.inspection(plot, offset, width < 620.))
                    .child(context)
                    .child(self.graph(plot.clone(), cx)),
            )
    }

    pub(super) fn comparison_pane(
        &self,
        plot: &Plot,
        offset: usize,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let bars = plot.bars();
        let compare = self.data.comparison();
        let symbol = compare.map(|(s, _)| s);
        let other = compare.map_or(&[][..], |(_, data)| data);
        let chart = Comparison::new(bars, other).expect("a plot contains at least one bar");
        let stats = (chart.spread, chart.correlation, chart.pairs);
        let (active, peer) = chart.points[offset];
        let axis = col()
            .w(px(76.))
            .pl_2()
            .flex_none()
            .justify_between()
            .children((0..=4).map(|i| {
                let price = chart.high + (chart.low - chart.high) * i as f64 / 4.;
                number(format!("{price:.2}%"), 11., QUIET).truncate()
            }));
        let warning = if bars.len() < 2 {
            Some("Need two observations")
        } else if compare.is_none() {
            Some("Choose a second ticker")
        } else if chart.points[0].1.is_none() || chart.points.last().is_some_and(|p| p.1.is_none())
        {
            Some("Missing peer endpoint")
        } else {
            None
        };
        let calendar = row()
            .gap_2()
            .h(px(29.))
            .flex_none()
            .child(number(
                date(&bars[offset].date, true),
                11.,
                if self.cursor.is_some() { COPPER } else { MUTED },
            ))
            .child(
                number(
                    format!(
                        "{}  {}",
                        key(&bars[0].instrument),
                        percent((bars.len() > 1).then_some(active))
                    ),
                    12.,
                    COPPER,
                )
                .truncate(),
            )
            .when_some(symbol, |s, other| {
                s.child(
                    number(
                        format!(
                            "{}  {}",
                            key(other),
                            percent(peer.filter(|_| bars.len() > 1))
                        ),
                        12.,
                        BLUE,
                    )
                    .truncate(),
                )
            })
            .child(spacer())
            .when_some(warning, |s, text| s.child(caption(text)));
        let legend = row()
            .h(px(28.))
            .gap_2()
            .flex_none()
            .child(caption("Spread"))
            .child(number(
                stats
                    .0
                    .map_or_else(|| "—".into(), |v| format!("{v:+.2} pp")),
                12.,
                movement(stats.0),
            ))
            .child(rule())
            .child(caption("Correlation"))
            .child(number(
                stats.1.map_or_else(|| "—".into(), |v| format!("{v:+.3}")),
                12.,
                INK,
            ))
            .child(caption(format!("{} pairs", stats.2)))
            .child(spacer())
            .when(width > 550., |s| {
                s.child(number(
                    format!(
                        "{} → {}",
                        date(&bars[0].date, false),
                        date(&bars[bars.len() - 1].date, false)
                    ),
                    11.,
                    MUTED,
                ))
            });
        let chart = div()
            .id("compare-chart")
            .flex_1()
            .min_w_0()
            .h_full()
            .cursor(CursorStyle::Crosshair)
            .on_mouse_move(cx.listener(Self::inspect))
            .on_hover(cx.listener(|d, inside: &bool, _, cx| {
                if !inside && d.cursor.take().is_some() {
                    cx.notify();
                }
            }))
            .child(curves(chart, self.cursor));
        let heading = strip("Relative performance")
            .when(width > 580., |s| s.child(caption("Rebased to 0%")))
            .child(spacer())
            .child(
                row()
                    .id("find-peer")
                    .px_1()
                    .h_full()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(|d, _, _, cx| d.open_launcher(true, cx)))
                    .child(label("Change peer   P", 12., BLUE)),
            );
        col()
            .h(px(((height - 121.) * 0.34).clamp(182., 375.)))
            .flex_none()
            .border_t_1()
            .border_color(rgb(EDGE))
            .child(heading)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .px_3()
                    .child(calendar)
                    .child(div().flex().flex_1().min_h_0().child(chart).child(axis))
                    .child(legend),
            )
    }
}

fn curves(comparison: Comparison, cursor: Option<usize>) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let width = f32::from(bounds.size.width);
            let height = f32::from(bounds.size.height);
            if width < 2. || height < 17. {
                return;
            }
            let n = comparison.points.len();
            let x = |i: usize| width * (i as f32 + 0.5) / n as f32;
            let y = |v: f64| {
                8. + (height - 16.)
                    * ((comparison.high - v) / (comparison.high - comparison.low)) as f32
            };
            let pt = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
            let rect = |w: &mut Window, x, y, width, height, color| {
                w.paint_quad(fill(
                    Bounds::new(pt(x, y), size(px(width), px(height))),
                    rgb(color),
                ));
            };
            for i in 0..=4 {
                rect(
                    window,
                    0.,
                    8. + (height - 16.) * i as f32 / 4.,
                    width,
                    1.,
                    GRID,
                );
            }
            for i in 0..=6 {
                rect(
                    window,
                    (width - 1.) * i as f32 / 6.,
                    8.,
                    1.,
                    height - 16.,
                    GRID,
                );
            }
            rect(window, 0., y(0.), width, 1., 0x405065);
            if let Some(i) = cursor {
                rect(window, x(i.min(n - 1)), 8., 1., height - 16., QUIET);
            }
            for (peer, color) in [(true, BLUE), (false, COPPER)] {
                let mut path = PathBuilder::stroke(px(1.8));
                let mut started = false;
                let mut has_line = false;
                let mut dots = Vec::new();
                for (index, &(asset, reference)) in comparison.points.iter().enumerate() {
                    let Some(value) = (if peer { reference } else { Some(asset) }) else {
                        started = false;
                        continue;
                    };
                    let p = pt(x(index), y(value));
                    if !started {
                        path.move_to(p);
                        started = true;
                    } else {
                        path.line_to(p);
                        has_line = true;
                    }
                    if index == cursor.unwrap_or(n - 1)
                        || (peer && index > 0 && comparison.points[index - 1].1.is_none())
                        || (peer
                            && comparison
                                .points
                                .get(index + 1)
                                .is_some_and(|p| p.1.is_none()))
                    {
                        dots.push((x(index), y(value)));
                    }
                }
                if has_line && let Ok(path) = path.build() {
                    window.paint_path(path, rgb(color));
                }
                for (x, y) in dots {
                    rect(window, x - 2.5, y - 2.5, 5., 5., color);
                }
            }
        },
    )
    .size_full()
}
