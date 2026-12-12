use super::*;
use crate::desk::company::HEADLINES;
use artha_research::{
    Headline, Scope,
    statements::{Financials, Frequency, StatementKind, Unit},
};

fn toggle(
    id: &'static str,
    label: &'static str,
    command: Command,
    active: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    tiny(id, label, Action::Company(command), active, cx)
}

fn paragraph(text: &str, color: u32, size: f32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 5.))
        .text_color(rgb(color))
        .child(text.to_owned())
}

fn stamp(item: &Headline) -> String {
    let timestamp = &item.published_at_ist;
    format!("{}  {}", date(&timestamp[..10], false), &timestamp[11..16])
}

fn missing(title: &str, detail: &str) -> Div {
    col()
        .p_4()
        .gap_2()
        .child(label(title, 15., INK))
        .child(paragraph(detail, MUTED, 13.))
}

impl Desk {
    pub(super) fn digest_tabs(&self, cx: &Context<Self>) -> Div {
        let events = self.controls.reader.events;
        let open = if events {
            Action::Panel(Some(Panel::Calendar))
        } else {
            Action::Company(Command::Section(Section::News))
        };
        row()
            .flex_none()
            .h(px(32.))
            .px_2()
            .bg(rgb(STRIP))
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(tiny(
                "digest-news",
                "News",
                if events {
                    Action::Company(Command::ToggleDigest)
                } else {
                    open
                },
                !events,
                cx,
            ))
            .child(tiny(
                "digest-events",
                "Events",
                if events {
                    open
                } else {
                    Action::Company(Command::ToggleDigest)
                },
                events,
                cx,
            ))
            .child(spacer())
            .child(tiny("digest-open", "Open  →", open, false, cx))
    }

    pub(super) fn news_digest(&self, short: bool, cx: &Context<Self>) -> Div {
        let snapshot = &self.data.company;
        let panel = col().flex_none().child(self.digest_tabs(cx));
        let page = match snapshot.page(0) {
            Some(Ok(page)) => page,
            Some(Err(err)) => return panel.child(paragraph(&err, DOWN, 12.).p_3()),
            None => {
                return panel.child(
                    paragraph("Open News to link a local headlines CSV.", MUTED, 12.).p_3(),
                );
            }
        };
        let panel = panel.child(
            caption(format!(
                "Through {} IST   /   {} references",
                date(&snapshot.cutoff, true),
                page.total
            ))
            .px_3()
            .py_1(),
        );
        if page.rows.is_empty() {
            return panel
                .child(paragraph("No headlines for this symbol by the cutoff.", MUTED, 12.).p_3());
        }
        panel.children(page.rows.iter().take(3).enumerate().map(|(i, item)| {
            col()
                .id(("digest-ref", i))
                .flex_none()
                .px_3()
                .py(px(if short { 3. } else { 5. }))
                .border_t_1()
                .border_color(rgb(GRID))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.action(Action::Company(Command::OpenHeadline(i)), cx)
                }))
                .child(
                    row()
                        .gap_2()
                        .child(number(stamp(item), 11., BLUE))
                        .child(caption(&item.publisher)),
                )
                .child(paragraph(&item.headline, INK, 12.))
        }))
    }

    fn source_line(&self, cx: &Context<Self>) -> Div {
        let reader = &self.controls.reader;
        let finance = reader.section == Section::Financials;
        let data = &self.data.company;
        let settings = &self.view.company;
        let file = if finance {
            &settings.financial_file
        } else {
            &settings.news_file
        };
        let source = if self.view.demo {
            "Synthetic demo".into()
        } else {
            file.as_deref().and_then(|p| p.file_name()).map_or_else(
                || "No source linked".into(),
                |name| name.to_string_lossy().into_owned(),
            )
        };
        let editing = reader.editing.is_some();
        let date_text = match &reader.editing {
            None => data.cutoff.clone(),
            Some(text) if text.is_empty() => "YYYY-MM-DD".into(),
            Some(text) => text.clone(),
        };
        let cutoff = row()
            .id("company-cutoff")
            .h(px(25.))
            .px_2()
            .gap_1()
            .cursor(CursorStyle::IBeam)
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(if editing { COPPER } else { EDGE }))
            .hover(|s| s.border_color(rgb(BLUE)))
            .on_click(
                cx.listener(|d, _, _, cx| d.action(Action::Company(Command::StartCutoff), cx)),
            )
            .child(number(date_text, 12., if editing { COPPER } else { INK }))
            .when(editing, |s| {
                s.child(div().w(px(1.)).h(px(14.)).bg(rgb(COPPER)))
            });
        row()
            .h(px(40.))
            .flex_none()
            .bg(rgb(STRIP))
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(
                label(
                    if finance {
                        "Financial statements"
                    } else {
                        "Company news"
                    },
                    14.,
                    INK,
                )
                .font_weight(FontWeight::SEMIBOLD),
            )
            .child(number(&data.symbol, 12., COPPER).truncate())
            .child(spacer())
            .child(caption(source).max_w(px(166.)))
            .when(!self.view.demo && file.is_some(), |s| {
                s.child(toggle(
                    "clear-source",
                    "Unlink",
                    Command::ClearSource,
                    false,
                    cx,
                ))
            })
            .child(rule())
            .child(caption("As of  ·  IST"))
            .child(cutoff)
            .when(settings.cutoff.is_some(), |s| {
                s.child(toggle(
                    "reset-cutoff",
                    "Use close",
                    Command::ResetCutoff,
                    false,
                    cx,
                ))
            })
    }

    pub(super) fn company_pane(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let panel = col()
            .min_w_0()
            .min_h_0()
            .flex_1()
            .overflow_hidden()
            .child(self.source_line(cx));
        let finance = self.controls.reader.section == Section::Financials;
        if self.loading {
            return panel.child(caption("Reading local research…").p_3());
        }
        let body = if finance {
            self.financials(width, height, cx)
        } else {
            self.news(width, height, cx)
        };
        panel.child(
            col()
                .id(("issuer-content", self.controls.reader.section as usize))
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .child(body),
        )
    }

    fn financials(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let inputs = &self.view.company;
        let reader = &self.controls.reader;
        let mut controls = row()
            .px_3()
            .h(px(37.))
            .gap_1()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE));
        for (id, name, value) in [
            ("issuer-q", "Quarterly", Frequency::Quarterly),
            ("issuer-a", "Annual", Frequency::Annual),
        ] {
            controls = controls.child(toggle(
                id,
                name,
                Command::Frequency(value),
                inputs.frequency == value,
                cx,
            ));
        }
        controls = controls.child(rule());
        for (id, name, value) in [
            ("issuer-con", "Consolidated", Scope::Consolidated),
            ("issuer-sa", "Standalone", Scope::Standalone),
        ] {
            controls = controls.child(toggle(
                id,
                name,
                Command::Scope(value),
                inputs.scope == value,
                cx,
            ));
        }
        controls = controls.child(spacer());
        for (id, name, unit) in [
            ("inr", "INR", Unit::Inr),
            ("lakh", "Lakh", Unit::Lakh),
            ("crore", "Crore", Unit::Crore),
        ] {
            controls = controls.child(toggle(
                id,
                name,
                Command::Unit(unit),
                reader.unit == unit,
                cx,
            ));
        }
        let content = col().flex_none().child(controls);
        let report = match &self.data.company.financials {
            None => return content.child(missing("Link a financial statements CSV", "Drop the normalized statements file here, or click Statements CSV. Only locally supplied financials are shown. This does not import market prices.")),
            Some(Err(err)) => return content.child(missing("Unable to read these statements", err)),
            Some(Ok(report)) if report.periods.is_empty() => return content.child(missing("No eligible filings", "Check the selected ticker, publication cutoff, scope and reporting frequency. Missing statements are never estimated.")),
            Some(Ok(report)) => report,
        };
        content.child(self.statement_table(report, width, height, cx))
    }

    fn statement_table(
        &self,
        report: &Financials,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let reader = &self.controls.reader;
        let count = report.periods.len();
        let active = reader.position.min(count - 1);
        let series = report.statement(reader.statement);
        let line_index = reader.line.min(series.lines.len() - 1);
        let selected = &series.lines[line_index];
        let cols = ((width - 248.) / if reader.unit == Unit::Inr { 128. } else { 104. })
            .floor()
            .clamp(3., 8.) as usize;
        let start = active / cols * cols;
        let end = (start + cols).min(count);
        let periods = &report.periods[start..end];
        let selected_period = &report.periods[active];
        let mut tabs = row().flex_none().h(px(38.)).px_3().gap_1();
        for kind in StatementKind::ALL {
            tabs = tabs.child(toggle(
                kind.label(),
                kind.label(),
                Command::Statement(kind),
                reader.statement == kind,
                cx,
            ));
        }
        let tabs = tabs
            .child(spacer())
            .when(start > 0, |s| {
                s.child(toggle(
                    "period-newer",
                    "← Newer",
                    Command::Position(start - 1),
                    false,
                    cx,
                ))
            })
            .child(caption(format!("{}–{} of {count}", start + 1, end)))
            .when(end < count, |s| {
                s.child(toggle(
                    "period-older",
                    "Older →",
                    Command::Position(end),
                    false,
                    cx,
                ))
            });
        let title_w = (width * 0.25).clamp(204., 240.);
        let title = row()
            .h(px(46.))
            .flex_none()
            .bg(rgb(STRIP))
            .px_3()
            .child(
                col()
                    .w(px(title_w))
                    .flex_none()
                    .gap_1()
                    .child(label(reader.unit.label(), 12., INK).font_weight(FontWeight::SEMIBOLD))
                    .child(caption("Period end  /  newest first")),
            )
            .children(periods.iter().enumerate().map(|(i, period)| {
                let at = start + i;
                col()
                    .id(("period", at))
                    .h_full()
                    .justify_center()
                    .min_w_0()
                    .flex_1()
                    .items_end()
                    .px_2()
                    .when(at == active, |s| s.bg(rgb(FOCUS)))
                    .hover(|s| s.bg(rgb(HOVER)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |desk, _, _, cx| {
                        desk.action(Action::Company(Command::Position(at)), cx)
                    }))
                    .child(
                        number(
                            format!("{}{}", period.label, if period.restated { "*" } else { "" }),
                            12.,
                            if active == at { COPPER } else { INK },
                        )
                        .truncate(),
                    )
                    .child(number(date(&period.period_end, true), 11., MUTED).truncate())
            }));
        let lines = series.lines.iter().enumerate().map(|(i, line)| {
            let chosen = i == line_index;
            row()
                .id(("financial-line", i))
                .h(px(if height < 780. { 24. } else { 28. }))
                .flex_none()
                .px_3()
                .border_b_1()
                .border_color(rgb(GRID))
                .when(chosen, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .on_click(cx.listener(move |desk, _, _, cx| {
                    desk.action(Action::Company(Command::SelectLine(i)), cx)
                }))
                .child(
                    label(line.label, 12., if chosen { COPPER } else { INK })
                        .w(px(title_w))
                        .flex_none()
                        .truncate(),
                )
                .children((start..end).map(|pos| {
                    let amount = line.values_paise[pos];
                    let tint = match amount {
                        None => QUIET,
                        Some(n) if n < 0 => DOWN,
                        Some(_) if pos == active => INK,
                        Some(_) => MUTED,
                    };
                    cell(
                        amount.map_or_else(|| "—".into(), |v| reader.unit.format(v)),
                        tint,
                    )
                    .px_2()
                    .py_1()
                    .when(pos == active && !chosen, |s| s.bg(rgb(PANEL)))
                }))
        });
        let selected_amount = selected.values_paise[active]
            .map_or_else(|| "Not reported".into(), |v| format!("₹{}", format_inr(v)));
        let basis = if !series.available[active] {
            "Statement unavailable"
        } else if selected_period.restated {
            "Restated"
        } else {
            "Original"
        };
        let detail = col()
            .px_3()
            .py_2()
            .gap_1()
            .flex_none()
            .child(
                row()
                    .gap_3()
                    .child(label(selected.label, 13., INK).font_weight(FontWeight::SEMIBOLD))
                    .child(number(&selected_period.label, 12., COPPER))
                    .child(number(selected_amount, 13., INK).truncate())
                    .child(spacer())
                    .child(caption(basis)),
            )
            .child(caption(format!(
                "{} to {}    /    Filed {}    /    {}    /    Source unit: {}",
                selected_period.period_start,
                selected_period.period_end,
                selected_period.filed_on,
                selected_period.source,
                selected_period.unit.label()
            )));
        let plot = financial_plot(
            &selected.values_paise[start..end],
            periods,
            active - start,
            reader.unit,
            start,
            cx,
        );
        col().flex_none().child(tabs).child(title).children(lines).child(detail).child(plot)
            .child(caption("Choose a row to chart it.  * Restated filing    /    — Not supplied    /    Select a period for source and exact INR.").px_3().py_2())
    }

    fn news(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        let reader = &self.controls.reader;
        let data = &self.data.company;
        let page = match data.page(reader.position) {
            None => {
                return missing(
                    "Link a headlines CSV",
                    "Drop a normalized headlines CSV here or choose Headlines CSV. This view reads metadata only. It never downloads an article or opens a link.",
                );
            }
            Some(Err(err)) => return missing("Unable to read these headlines", &err),
            Some(Ok(page)) if page.rows.is_empty() => {
                return missing(
                    "No matching references",
                    "No headlines for this exact ticker and publication cutoff. Local data may not cover this period.",
                );
            }
            Some(Ok(page)) => page,
        };
        let active = reader
            .position
            .saturating_sub(page.offset)
            .min(page.rows.len() - 1);
        let selected = &page.rows[active];
        let end = page.offset + page.rows.len();
        let top = row()
            .flex_none()
            .px_3()
            .h(px(36.))
            .gap_2()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(label(&selected.issuer, 13., INK).truncate())
            .child(caption("Newest first  /  IST"))
            .child(spacer())
            .when(page.offset > 0, |s| {
                s.child(toggle(
                    "newer-refs",
                    "← Newer",
                    Command::Position(page.offset.saturating_sub(HEADLINES)),
                    false,
                    cx,
                ))
            })
            .child(caption(format!(
                "{}–{end} of {}",
                page.offset + 1,
                page.total
            )))
            .when_some(page.next_offset, |s, next| {
                s.child(toggle(
                    "older-refs",
                    "Older →",
                    Command::Position(next),
                    false,
                    cx,
                ))
            });
        let with_publisher = width > 810.;
        let cols = row()
            .flex_none()
            .px_3()
            .h(px(25.))
            .gap_3()
            .bg(rgb(PANEL))
            .child(caption("PUBLISHED").w(px(106.)))
            .when(with_publisher, |s| {
                s.child(caption("PUBLISHER").w(px(135.)))
            })
            .child(caption("HEADLINE").flex_1())
            .child(caption("CLOSE").w(px(80.)).text_right())
            .child(caption("CHG %").w(px(62.)).text_right());
        let rows = page.rows.iter().enumerate().map(|(i, item)| {
            let position = page.offset + i;
            let index = self.linked_session(item);
            let change = index.and_then(|at| self.data.indicators[at].return_1_pct);
            row()
                .id(("headline", position))
                .flex_none()
                .px_3()
                .gap_3()
                .h(px(if height < 790. { 34. } else { 40. }))
                .border_b_1()
                .border_color(rgb(GRID))
                .when(i == active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.action(Action::Company(Command::Position(position)), cx)
                }))
                .child(
                    number(stamp(item), 12., if i == active { COPPER } else { MUTED })
                        .w(px(106.))
                        .flex_none(),
                )
                .when(with_publisher, |s| {
                    s.child(
                        label(&item.publisher, 12., BLUE)
                            .w(px(135.))
                            .flex_none()
                            .truncate(),
                    )
                })
                .child(
                    label(&item.headline, 13., INK)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .child(
                    number(
                        index.map_or_else(
                            || "—".into(),
                            |j| format_inr(self.data.bars[j].close_paise),
                        ),
                        12.,
                        INK,
                    )
                    .w(px(80.))
                    .text_right()
                    .truncate(),
                )
                .child(
                    number(percent(change), 12., movement(change))
                        .w(px(62.))
                        .text_right()
                        .truncate(),
                )
        });
        let mut context = col()
            .flex_none()
            .px_3()
            .py_3()
            .gap_2()
            .bg(rgb(PANEL))
            .child(
                row()
                    .gap_2()
                    .child(label(&selected.publisher, 13., BLUE))
                    .child(rule())
                    .child(number(&selected.published_at_ist, 12., MUTED))
                    .child(spacer())
                    .child(caption("Reference only")),
            )
            .child(paragraph(&selected.headline, INK, 17.))
            .child(
                row()
                    .gap_3()
                    .child(
                        number(&selected.link, 12., MUTED)
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(toggle(
                        "copy-reference",
                        if reader.copied { "Copied" } else { "Copy URL" },
                        Command::CopyUrl,
                        reader.copied,
                        cx,
                    )),
            );
        if let Some(index) = self.linked_session(selected) {
            let bar = &self.data.bars[index];
            let visible = self.data.bars.len() - index <= RANGES[3] + 1;
            context = context.child(
                row()
                    .gap_2()
                    .h(px(32.))
                    .border_t_1()
                    .border_color(rgb(EDGE))
                    .child(caption("Session"))
                    .child(number(date(&bar.date, true), 12., INK))
                    .child(spacer())
                    .children(
                        [
                            ("O", bar.open_paise),
                            ("H", bar.high_paise),
                            ("L", bar.low_paise),
                            ("C", bar.close_paise),
                        ]
                        .map(|(name, amount)| {
                            row()
                                .gap_1()
                                .min_w_0()
                                .child(caption(name))
                                .child(number(format_inr(amount), 12., INK).truncate())
                        }),
                    )
                    .child(spacer())
                    .when(visible, |s| {
                        s.child(toggle(
                            "show-news-price",
                            "Show on chart →",
                            Command::ShowSession(index),
                            false,
                            cx,
                        ))
                    }),
            );
        }
        let mut body = col()
            .flex_none()
            .child(top)
            .child(cols)
            .children(rows)
            .child(context);
        if let Some(index) = self.linked_session(selected)
            && let Some(plot) = Plot::through(&self.data, index + 1, 40)
        {
            let bar = &self.data.bars[index];
            let sessions = plot.bars().len() - 1;
            let heading = strip("Daily price & volume")
                .child(caption(format!("Through {} IST", date(&bar.date, true))))
                .child(spacer())
                .child(caption("Volume"))
                .child(number(volume(bar.volume), 12., INK))
                .child(rule())
                .child(caption(format!("{sessions} sessions")))
                .child(number(percent(plot.change), 12., movement(plot.change)));
            let pixels = (height - 300. - page.rows.len() as f32 * 40.).clamp(206., 306.);
            body = body.child(heading).child(
                col()
                    .h(px(pixels))
                    .px_3()
                    .pt_2()
                    .flex_none()
                    .child(self.graph_with_cursor(plot, false, cx)),
            );
        }
        body.child(paragraph("Prices are closing observations on the publication date in India. They are not intraday quotes or evidence of a news reaction. A dash means no matching observation.", QUIET, 12.).px_3().py_2())
    }

    fn linked_session(&self, item: &Headline) -> Option<usize> {
        if self.data.selected()?.symbol != item.instrument {
            return None;
        }
        let date = &item.published_at_ist[..10];
        self.data
            .bars
            .binary_search_by(|bar| bar.date.as_str().cmp(date))
            .ok()
    }
}

fn financial_plot(
    values: &[Option<i64>],
    periods: &[artha_research::statements::Period],
    active: usize,
    unit: Unit,
    start: usize,
    cx: &Context<Desk>,
) -> Div {
    // Zero has a shared physical baseline. Missing values have no bar, and a
    // reported zero is printed explicitly. Newest period is leftmost, as above.
    let low = values.iter().flatten().min().copied().unwrap_or(0).min(0) as f64;
    let high = values.iter().flatten().max().copied().unwrap_or(0).max(0) as f64;
    let scale = 84. / (high - low).max(1.);
    let zero = (high * scale) as f32;
    div()
        .flex()
        .flex_none()
        .h(px(134.))
        .mx_3()
        .border_1()
        .border_color(rgb(EDGE))
        .children(values.iter().enumerate().map(|(i, value)| {
            let ink = match value {
                Some(v) if *v < 0 => DOWN,
                _ if active == i => COPPER,
                _ => BLUE,
            };
            let height = value.map_or(0., |n| (n.unsigned_abs() as f64 * scale) as f32);
            let position = start + i;
            col()
                .id(("statement-bar", position))
                .flex_1()
                .min_w_0()
                .items_center()
                .justify_center()
                .when(active == i, |s| s.bg(rgb(PANEL)))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.action(Action::Company(Command::Position(position)), cx)
                }))
                .child(
                    number(
                        value.map_or_else(|| "—".into(), |v| unit.format(v)),
                        11.,
                        ink,
                    )
                    .max_w_full()
                    .truncate(),
                )
                .child(
                    div()
                        .w_full()
                        .relative()
                        .h(px(87.))
                        .child(
                            div()
                                .absolute()
                                .top(px(zero + 1.))
                                .h(px(1.))
                                .w_full()
                                .bg(rgb(EDGE)),
                        )
                        .when(height > 0., |s| {
                            s.child(
                                div()
                                    .absolute()
                                    .left(relative(0.28))
                                    .w(relative(0.44))
                                    .top(px(if value.is_some_and(|v| v < 0) {
                                        zero + 2.
                                    } else {
                                        zero - height + 1.
                                    }))
                                    .h(px(height.max(1.)))
                                    .bg(rgb(ink)),
                            )
                        }),
                )
                .child(number(&periods[i].label, 11., MUTED).truncate())
        }))
}
