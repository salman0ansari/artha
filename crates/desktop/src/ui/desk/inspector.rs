use super::*;
use artha_research::Scope;
use gpui::{Bounds, PathBuilder, canvas, fill, point, size};

fn data_row(name: &str, value: String, secondary: String, height: f32) -> Div {
    row()
        .px_3()
        .gap_1()
        .h(px(height))
        .flex_none()
        .border_t_1()
        .border_color(rgb(GRID))
        .child(label(name, 12., MUTED).w(px(83.)).truncate())
        .child(cell(value, INK))
        .child(cell(secondary, MUTED))
}

fn panel_link(id: &'static str, name: &str, panel: Panel, cx: &Context<Desk>) -> Div {
    strip(name).child(spacer()).child(
        row()
            .id(id)
            .cursor_pointer()
            .px_1()
            .h_full()
            .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Panel(Some(panel)), cx)))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(label("Open  →", 12., BLUE)),
    )
}

fn note(content: &str) -> Div {
    label(content, 12., MUTED).truncate().p_3()
}

impl Desk {
    pub(super) fn inspector(
        &self,
        plot: &Plot,
        offset: usize,
        short: bool,
        width: f32,
        cx: &Context<Self>,
    ) -> Div {
        let study = &self.data.indicators[plot.start + offset];
        let formatted =
            |value: Option<f64>| value.map_or_else(|| "—".into(), |v| format_inr(v.round() as i64));
        let date_tag = date(&study.date, false);
        let price = study.close_paise as f64;
        let height = if short { 21. } else { 24. };
        let mut studies = col()
            .flex_none()
            .child(
                strip("Technicals")
                    .child(spacer())
                    .child(number(date_tag, 11., MUTED)),
            )
            .child(
                row()
                    .h(px(23.))
                    .px_3()
                    .gap_1()
                    .child(caption("AVERAGE").w(px(83.)))
                    .child(caption("INR").flex_1().text_right())
                    .child(caption("CLOSE VS").flex_1().text_right()),
            );
        for (title, value) in [
            ("SMA 20", study.sma_20_paise),
            ("SMA 50", study.sma_50_paise),
            ("EMA 20", study.ema_20_paise),
        ] {
            let delta = value.map(|v| (price - v) * 100. / v);
            studies = studies.child(
                row()
                    .px_3()
                    .gap_1()
                    .h(px(height))
                    .border_t_1()
                    .border_color(rgb(GRID))
                    .child(label(title, 12., if title == "SMA 20" { MA } else { MUTED }).w(px(83.)))
                    .child(cell(formatted(value), INK))
                    .child(cell(percent(delta), movement(delta))),
            );
        }
        let rsi = study
            .rsi_14
            .map_or_else(|| "—".to_owned(), |v| format!("{v:.2}"));
        let series = &self.data.indicators[plot.start..];
        let momentum = series.iter().map(|i| i.rsi_14).collect::<Vec<_>>();
        let bars = series.iter().map(|i| i.histogram_paise).collect::<Vec<_>>();
        let chart_h = if short { 33. } else { 44. };
        let momentum_line = col()
            .flex_none()
            .px_3()
            .border_t_1()
            .border_color(rgb(GRID))
            .mb_1()
            .child(
                row()
                    .h(px(height + 1.))
                    .gap_2()
                    .child(label("RSI 14", 12., LILAC))
                    .child(number(rsi, 12., INK))
                    .child(spacer())
                    .child(caption("30 / 70")),
            )
            .child(oscillator(momentum, self.cursor, chart_h, false));
        let histogram = col()
            .flex_none()
            .px_3()
            .mb_1()
            .child(
                row()
                    .h(px(height + 1.))
                    .gap_2()
                    .child(label("MACD", 12., MUTED))
                    .child(number(formatted(study.macd_paise), 12., INK))
                    .child(spacer())
                    .child(caption("Signal"))
                    .child(number(formatted(study.signal_paise), 12., INK)),
            )
            .child(oscillator(bars, self.cursor, chart_h, true));
        col()
            .w(px(width))
            .flex_none()
            .border_l_1()
            .border_color(rgb(EDGE))
            .bg(rgb(PANEL))
            .child(
                col()
                    .id("desk-inspector")
                    .size_full()
                    .overflow_y_scroll()
                    .child(studies)
                    .child(momentum_line)
                    .child(histogram)
                    .child(self.filing_excerpt(height, cx))
                    .child(if self.controls.reader.events {
                        self.calendar_excerpt(short, cx)
                    } else {
                        self.news_digest(short, cx)
                    }),
            )
    }

    fn filing_excerpt(&self, height: f32, cx: &Context<Self>) -> Div {
        let panel = col().flex_none().child(panel_link(
            "open-filings",
            "Company filings",
            Panel::Filings,
            cx,
        ));
        let (rows, as_of) = match &self.data.brief.filings {
            Excerpt::Unlinked => return panel.child(note("Open Filings to link a local CSV.")),
            Excerpt::Failed(err) => return panel.child(note(err)),
            Excerpt::Ready { as_of, rows } => (rows, as_of),
        };
        let panel = panel.child(
            row()
                .h(px(25.))
                .px_3()
                .gap_2()
                .child(caption(format!("As of {} IST", date(as_of, true))))
                .child(spacer())
                .child(caption("INR")),
        );
        let Some(first) = rows.first() else {
            return panel.child(note("No filing for this ticker at the cutoff."));
        };
        let prior = rows.get(1);
        let heading = row()
            .h(px(22.))
            .px_3()
            .gap_1()
            .child(caption("PERIOD END").w(px(83.)))
            .children([Some(first), prior].map(|item| {
                let date = item.map_or_else(|| "—".into(), |v| date(&v.period_end, true));
                number(date, 11., BLUE)
                    .flex_1()
                    .min_w_0()
                    .text_right()
                    .truncate()
            }));
        let scope = |s| match s {
            Scope::Consolidated => "Consol.",
            Scope::Standalone => "Standalone",
        };
        let mut panel = panel
            .child(heading)
            .child(data_row(
                "Scope",
                scope(first.scope).into(),
                prior.map_or("—", |v| scope(v.scope)).into(),
                height,
            ))
            .child(data_row(
                "Revenue",
                mini_amount(first.revenue_paise),
                mini_amount(prior.and_then(|f| f.revenue_paise)),
                height,
            ))
            .child(data_row(
                "Net profit",
                mini_amount(first.net_profit_paise),
                mini_amount(prior.and_then(|f| f.net_profit_paise)),
                height,
            ))
            .child(data_row(
                "Net margin",
                percent(first.net_margin_pct),
                percent(prior.and_then(|f| f.net_margin_pct)),
                height,
            ))
            .child(data_row(
                "Debt / eq.",
                ratio(first.debt_to_equity),
                ratio(prior.and_then(|f| f.debt_to_equity)),
                height,
            ));
        panel = panel.child(caption(&first.source).px_3().py_1());
        panel
    }

    fn calendar_excerpt(&self, short: bool, cx: &Context<Self>) -> Div {
        let pane = col().flex_none().child(self.digest_tabs(cx));
        let (events, as_of) = match &self.data.brief.events {
            Excerpt::Unlinked => return pane.child(note("Open Calendar to link a local CSV.")),
            Excerpt::Failed(err) => return pane.child(note(err)),
            Excerpt::Ready { as_of, rows } => (rows, as_of),
        };
        let pane = pane.child(
            caption(format!("Scheduled as of {} IST", date(as_of, true)))
                .px_3()
                .py_1(),
        );
        if events.is_empty() {
            return pane.child(note("No matching events in this window."));
        }
        pane.children(events.iter().map(|event| {
            let kind = format!("{:?}", event.kind);
            row()
                .h(px(if short { 36. } else { 42. }))
                .px_3()
                .gap_2()
                .border_t_1()
                .border_color(rgb(GRID))
                .child(number(
                    date(&event.event_date, false),
                    12.,
                    if event.instrument.is_some() {
                        COPPER
                    } else {
                        MUTED
                    },
                ))
                .child(
                    col()
                        .flex_1()
                        .min_w_0()
                        .child(label(&event.title, 12., INK).truncate())
                        .child(caption(format!(
                            "{}   /   {kind}",
                            event.instrument.as_deref().unwrap_or("Market")
                        ))),
                )
        }))
    }
}

fn ratio(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.2}x"))
}

fn oscillator(
    values: Vec<Option<f64>>,
    cursor: Option<usize>,
    height: f32,
    histogram: bool,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            let h = f32::from(bounds.size.height);
            if w < 2. || h < 2. || values.is_empty() {
                return;
            }
            let n = values.len();
            let step = w / n as f32;
            let x = |i: usize| (i as f32 + 0.5) * step;
            let peak = values
                .iter()
                .flatten()
                .map(|v| v.abs())
                .fold(0.0_f64, f64::max)
                .max(1e-12);
            let pt = |x, y| bounds.origin + point(px(x), px(y));
            let rect = |window: &mut Window, x, y, width, height, color| {
                window.paint_quad(fill(
                    Bounds::new(pt(x, y), size(px(width), px(height))),
                    rgb(color),
                ));
            };
            if histogram {
                rect(window, 0., h / 2., w, 1., EDGE);
                for (i, value) in values.iter().enumerate() {
                    if let Some(v) = value {
                        let bar = (v / peak) as f32 * (h / 2. - 1.);
                        let width = (step * 0.65).clamp(1., 12.);
                        rect(
                            window,
                            x(i) - width / 2.,
                            h / 2. - bar.max(0.),
                            width,
                            bar.abs(),
                            movement(Some(*v)),
                        );
                    }
                }
            } else {
                rect(window, 0., h * 0.3, w, 1., EDGE);
                rect(window, 0., h * 0.7, w, 1., EDGE);
                let mut path = PathBuilder::stroke(px(1.6));
                let mut started = false;
                let mut has_line = false;
                for (i, v) in values.iter().enumerate() {
                    let Some(value) = v else {
                        started = false;
                        continue;
                    };
                    let p = pt(x(i), h * (1. - (*value as f32 / 100.)));
                    if started {
                        path.line_to(p);
                        has_line = true;
                    } else {
                        path.move_to(p);
                        started = true;
                    }
                }
                if has_line && let Ok(path) = path.build() {
                    window.paint_path(path, rgb(LILAC));
                }
            }
            if let Some(i) = cursor {
                rect(window, x(i.min(n - 1)), 0., 1., h, QUIET);
            }
        },
    )
    .w_full()
    .h(px(height))
}
