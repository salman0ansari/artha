//! Paged, off-line research. Render just the visible rows and one inspector.
use super::*;
use crate::research::{Field, Form, Sheet, page_size};
use artha_derivatives::Contract;
use artha_overview::Overview;

impl Desk {
    pub(super) fn research_panel(
        &self,
        panel: Panel,
        compact: bool,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.explorer;
        let form = state.form();
        let mut main = col()
            .flex_1()
            .min_w_0()
            .px(px(if compact { 16. } else { 24. }))
            .pt_4()
            .pb_3()
            .gap_3();
        let title = row()
            .flex_none()
            .justify_between()
            .child(label(panel.title(), 23., INK).font_family(SERIF))
            .when(state.sheet.is_some(), |s| {
                s.child(number(
                    format!("As of  {}  IST", form.value(Field::AsOf)),
                    12.,
                    COPPER,
                ))
            });
        main = main.child(title);
        if let Some(sheet) = state.sheet.as_ref() {
            let n = state.count();
            let page = page_size(height);
            let start = state.at / page * page;
            let end = (start + page).min(n);
            main = main.child(self.heading(sheet, form, cx));
            if n == 0 {
                main = main.child(message("No matching records", "Check the dates, instrument and source file. Missing observations are never filled with zero."));
            } else {
                let mut table = col().flex_none().child(columns(sheet, state.members));
                for i in start..end {
                    let active = i == state.at;
                    let line = row()
                        .id(("record", i))
                        .h(px(41.))
                        .flex_none()
                        .overflow_hidden()
                        .border_t_1()
                        .border_color(rgb(GRID))
                        .when(active, |s| s.bg(rgb(TINT)))
                        .when(!active, |s| s.hover(|s| s.bg(rgb(PANEL))))
                        .cursor_pointer()
                        .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Inspect(i), cx)))
                        .child(record(sheet, i, state.members, active));
                    table = table.child(line);
                }
                let pages = row()
                    .flex_none()
                    .justify_between()
                    .gap_3()
                    .border_t_1()
                    .border_color(rgb(EDGE))
                    .pt_2()
                    .child(number(format!("{}–{end} of {n}", start + 1), 11., MUTED))
                    .child(
                        row()
                            .gap_2()
                            .child(button(
                                "prev-page",
                                "Previous",
                                Action::Inspect(start.saturating_sub(page)),
                                if start == 0 {
                                    Tone::Disabled
                                } else {
                                    Tone::Secondary
                                },
                                cx,
                            ))
                            .child(button(
                                "next-page",
                                "Next",
                                Action::Inspect(end),
                                if end == n {
                                    Tone::Disabled
                                } else {
                                    Tone::Secondary
                                },
                                cx,
                            )),
                    );
                let body = col()
                    .id(("research-scroll", panel as usize))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .gap_3()
                    .child(table.child(pages))
                    .child(inspector(sheet, state.at, state.members));
                main = main.child(body);
            }
        } else if let Some(error) = &self.error {
            main = main.child(message("Cannot read this view", error));
        } else if self.loading {
            main = main.child(message(
                "Reading data…",
                "Validating dates and source records locally.",
            ));
        } else {
            let (title, prompt) = if form.path.is_some() || self.view.demo {
                (
                    "Set the research inputs",
                    "Complete the fields, then press Enter or Apply.",
                )
            } else {
                (
                    panel.prompt(),
                    "Drop one matching CSV here or use Choose CSV. This view reads the file without importing it.",
                )
            };
            main = main.child(message(title, prompt));
        }
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(self.inputs(panel, compact, cx))
            .child(main)
    }

    fn inputs(&self, panel: Panel, compact: bool, cx: &Context<Self>) -> Div {
        let demo = self.view.demo;
        let busy = self.loading || self.picking;
        let form = self.explorer.form();
        let tabs: &[(Panel, &str)] = if panel.market() {
            &[(Panel::Breadth, "Breadth"), (Panel::Macro, "Macro & flows")]
        } else {
            &[
                (Panel::Filings, "Filings"),
                (Panel::Calendar, "Calendar"),
                (Panel::Options, "Options"),
            ]
        };
        let tabs = row()
            .flex_none()
            .justify_between()
            .children(tabs.iter().map(|&(p, title)| {
                button(title, title, Action::Panel(Some(p)), choice(panel == p), cx)
            }));
        let mut source = col()
            .gap_2()
            .flex_none()
            .border_t_1()
            .border_color(rgb(EDGE))
            .pt_3()
            .child(label("SOURCE", 10., QUIET));
        if demo {
            source = source.child(label("Bundled synthetic example", 13., COPPER));
        } else {
            source = source.child(
                row()
                    .gap_1()
                    .child(button(
                        "source",
                        "Choose CSV",
                        Action::Open,
                        if busy {
                            Tone::Disabled
                        } else {
                            Tone::Secondary
                        },
                        cx,
                    ))
                    .when(form.path.is_some(), |s| {
                        s.child(button(
                            "forget",
                            "Clear",
                            Action::Forget,
                            if busy { Tone::Disabled } else { Tone::Quiet },
                            cx,
                        ))
                    }),
            );
            if let Some(name) = form.path.as_deref().and_then(|p| p.file_name()) {
                source = source.child(label(name.to_string_lossy(), 12., COPPER).truncate());
            }
        }
        let mut controls = col()
            .id(("inputs", panel as usize))
            .size_full()
            .overflow_y_scroll()
            .py_4()
            .px(px(if compact { 12. } else { 17. }))
            .gap_4()
            .child(tabs)
            .child(source);
        for &f in panel.fields() {
            let text = form.value(f);
            let editing = self.explorer.field == Some(f);
            let selected = editing && self.explorer.replace && !text.is_empty();
            let display = if text.is_empty() {
                f.placeholder()
            } else {
                text
            };
            let input = row()
                .id(f.label())
                .cursor(CursorStyle::IBeam)
                .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Focus(f), cx)))
                .h(px(32.))
                .px_2()
                .gap_1()
                .rounded(px(4.))
                .bg(rgb(BASE))
                .border_1()
                .border_color(rgb(if editing { COPPER } else { EDGE }))
                .child(
                    number(display, 12., if text.is_empty() { QUIET } else { INK })
                        .truncate()
                        .when(selected, |s| s.bg(rgb(0x5d452e))),
                )
                .when(editing && !selected, |s| {
                    s.child(div().h(px(14.)).w(px(1.)).bg(rgb(COPPER)))
                });
            controls = controls.child(
                col()
                    .gap_1()
                    .flex_none()
                    .child(label(f.label(), 11., MUTED))
                    .child(input),
            );
        }
        controls = controls
            .child(button(
                "apply",
                if self.loading { "Reading…" } else { "Apply" },
                Action::Refresh,
                if busy || !self.explorer.ready(demo) {
                    Tone::Disabled
                } else {
                    Tone::Primary
                },
                cx,
            ))
            .child(paragraph(hint(panel), 12., MUTED).flex_none())
            .when(!demo, |s| {
                s.child(label("CSV  ·  8 MiB  ·  50,000 rows max", 11., QUIET).flex_none())
            });
        col()
            .flex_none()
            .w(px(if compact { 241. } else { 262. }))
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(controls)
    }

    fn heading(&self, sheet: &Sheet, form: &Form, cx: &Context<Self>) -> Div {
        let body = col().gap_2().flex_none();
        let description = match sheet {
            Sheet::Breadth(o) => {
                let members = self.explorer.members;
                let prior = o.previous_session.as_deref().unwrap_or("—");
                let b = &o.breadth;
                return body
                    .child(
                        row()
                            .justify_between()
                            .child(
                                label(
                                    format!(
                                        "Prior session  {prior}    ·    {} unmapped",
                                        o.unmapped.len()
                                    ),
                                    12.,
                                    MUTED,
                                )
                                .truncate(),
                            )
                            .child(
                                row()
                                    .gap_1()
                                    .child(button(
                                        "sectors",
                                        "Sectors",
                                        Action::Members(false),
                                        choice(!members),
                                        cx,
                                    ))
                                    .child(button(
                                        "members",
                                        "Instruments",
                                        Action::Members(true),
                                        choice(members),
                                        cx,
                                    )),
                            ),
                    )
                    .child(
                        row()
                            .justify_between()
                            .child(number(
                                format!("{} / {} compared", b.compared(), b.total),
                                12.,
                                INK,
                            ))
                            .child(number(format!("{} up", b.advanced), 12., UP))
                            .child(number(format!("{} flat", b.unchanged), 12., MUTED))
                            .child(number(format!("{} down", b.declined), 12., DOWN))
                            .child(number(
                                format!("Mean {}", percent(b.equal_weight_return_pct)),
                                12.,
                                movement(b.equal_weight_return_pct),
                            )),
                    )
                    .child(breadth_strip(o));
            }
            Sheet::Macro(_) => {
                "Macro releases and institutional flows  /  Latest visible revision per observation"
                    .into()
            }
            Sheet::Calendar(_) => format!(
                "Scheduled through {} inclusive  /  Announcements known by the cutoff",
                form.value(Field::Through)
            ),
            Sheet::Filings(_) => format!(
                "{}   /   Latest visible filing per period and scope   /   INR",
                form.value(Field::Instrument)
            ),
            Sheet::Options(c) => format!(
                "{}   /   European model   /   Risk-free {}%   /   Dividend {}%",
                c.instrument, c.risk_free_pct, c.dividend_pct
            ),
        };
        body.child(label(description, 13., MUTED).truncate())
    }
}

fn hint(panel: Panel) -> &'static str {
    match panel {
        Panel::Breadth => {
            "Pair a sector mapping with local closes. Equal-weight means use both dates only. No split adjustments or index tracking."
        }
        Panel::Macro => {
            "Use dated macro, FII or DII observations. Flow amounts are in rupees, not crores."
        }
        Panel::Filings => {
            "Use a fundamentals CSV. Later revisions replace earlier versions for the same period and scope."
        }
        Panel::Calendar => {
            "Use an event calendar CSV. Dates are scheduled, not confirmations that an event occurred."
        }
        Panel::Options => {
            "European Black–Scholes per unit, ACT/365F. Enter annual continuous rates in percent. Quotes and spot come from the options CSV only."
        }
    }
}

fn paragraph(text: &str, size: f32, color: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 6.))
        .text_color(rgb(color))
        .child(text.to_owned())
}

fn message(title: &str, subtitle: &str) -> Div {
    col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_3()
        .px_5()
        .mb_4()
        .border_1()
        .border_dashed()
        .border_color(rgb(EDGE))
        .rounded(px(6.))
        .child(label(title, 18., INK))
        .child(paragraph(subtitle, 13., MUTED).max_w(px(520.)))
}

fn breadth_strip(o: &Overview) -> Div {
    let b = &o.breadth;
    let n = b.total.max(1) as f32;
    row().w_full().h(px(5.)).bg(rgb(EDGE)).children(
        [(b.advanced, UP), (b.unchanged, MUTED), (b.declined, DOWN)]
            .into_iter()
            .map(|(count, color)| div().w(relative(count as f32 / n)).h_full().bg(rgb(color))),
    )
}

fn columns(sheet: &Sheet, members: bool) -> Div {
    let titles: &[(&str, f32)] = match sheet {
        Sheet::Breadth(_) if members => &[
            ("Instrument", 22.),
            ("Sector", 25.),
            ("Last close", 18.),
            ("Status", 19.),
            ("Change", 16.),
        ],
        Sheet::Breadth(_) => &[
            ("Sector", 34.),
            ("Compared", 18.),
            ("Up", 10.),
            ("Flat", 10.),
            ("Down", 12.),
            ("Mean", 16.),
        ],
        Sheet::Macro(_) => &[
            ("Series", 32.),
            ("Kind", 10.),
            ("Observed", 17.),
            ("Published", 17.),
            ("Value", 24.),
        ],
        Sheet::Filings(_) => &[
            ("Period end", 17.),
            ("Scope", 19.),
            ("Filed", 17.),
            ("Revenue", 17.),
            ("Profit", 17.),
            ("Margin", 13.),
        ],
        Sheet::Calendar(_) => &[
            ("Scheduled", 17.),
            ("Event", 32.),
            ("Kind", 16.),
            ("Instrument", 18.),
            ("Announced", 17.),
        ],
        Sheet::Options(_) => &[
            ("Expiry", 20.),
            ("Strike ₹", 16.),
            ("Call IV", 16.),
            ("Call Δ", 16.),
            ("Put IV", 16.),
            ("Put Δ", 16.),
        ],
    };
    row()
        .w_full()
        .h(px(25.))
        .flex_none()
        .children(titles.iter().map(|&(name, w)| {
            label(name, 11., QUIET)
                .w(relative(w / 100.))
                .px_1()
                .truncate()
        }))
}

fn money(value: Option<i64>) -> String {
    value.map_or_else(|| "—".into(), format_inr)
}

fn ratio(value: Option<f64>) -> String {
    value.map_or_else(|| "—".into(), |v| format!("{v:.2}"))
}

fn record(sheet: &Sheet, i: usize, members: bool, active: bool) -> Div {
    let mark = if active { COPPER } else { INK };
    let cell = |s: String, width: f32, color: u32| {
        number(s, 12., color)
            .w(relative(width / 100.))
            .px_1()
            .truncate()
    };
    let text = |s: &str, width: f32, color: u32| {
        label(s, 13., color)
            .w(relative(width / 100.))
            .px_1()
            .truncate()
    };
    let body = row().w_full();
    match sheet {
        Sheet::Breadth(o) if members => {
            let r = &o.rows[i];
            body.child(cell(r.instrument.clone(), 22., mark))
                .child(text(&r.sector, 25., MUTED))
                .child(cell(money(r.last_close_paise), 18., INK))
                .child(text(&r.status.to_string().replace('_', " "), 19., MUTED))
                .child(cell(percent(r.return_pct), 16., movement(r.return_pct)))
        }
        Sheet::Breadth(o) => {
            let r = &o.sectors[i];
            let b = &r.breadth;
            body.child(text(&r.sector, 34., mark))
                .child(cell(format!("{} / {}", b.compared(), b.total), 18., MUTED))
                .child(cell(b.advanced.to_string(), 10., UP))
                .child(cell(b.unchanged.to_string(), 10., MUTED))
                .child(cell(b.declined.to_string(), 12., DOWN))
                .child(cell(
                    percent(b.equal_weight_return_pct),
                    16.,
                    movement(b.equal_weight_return_pct),
                ))
        }
        Sheet::Macro(rows) => {
            let r = &rows[i];
            body.child(text(&r.series, 32., mark))
                .child(cell(r.kind.to_string().to_uppercase(), 10., MA))
                .child(cell(r.observed_on.clone(), 17., MUTED))
                .child(cell(r.published_on.clone(), 17., MUTED))
                .child(cell(format!("{} {}", r.value, r.unit), 24., INK))
        }
        Sheet::Filings(rows) => {
            let r = &rows[i];
            body.child(cell(r.period_end.clone(), 17., mark))
                .child(text(&format!("{:?}", r.scope), 19., MUTED))
                .child(cell(r.filed_on.clone(), 17., MUTED))
                .child(cell(money(r.revenue_paise), 17., INK))
                .child(cell(money(r.net_profit_paise), 17., INK))
                .child(cell(
                    percent(r.net_margin_pct),
                    13.,
                    movement(r.net_margin_pct),
                ))
        }
        Sheet::Calendar(rows) => {
            let r = &rows[i];
            body.child(cell(r.event_date.clone(), 17., mark))
                .child(text(&r.title, 32., INK))
                .child(text(&format!("{:?}", r.kind), 16., MA))
                .child(cell(
                    r.instrument.clone().unwrap_or_else(|| "—".into()),
                    18.,
                    INK,
                ))
                .child(cell(r.announced_on.clone(), 17., MUTED))
        }
        Sheet::Options(c) => {
            let r = &c.rows[i];
            let mut line = body.child(cell(r.expiry.clone(), 20., mark)).child(cell(
                format_inr(r.strike_paise),
                16.,
                INK,
            ));
            for side in [&r.call, &r.put] {
                let model = side.as_ref().and_then(|s| s.model.as_ref());
                let (iv, delta) = model.map_or(("—".into(), "—".into()), |g| {
                    (format!("{:.2}%", g.iv_pct), format!("{:.4}", g.delta))
                });
                line = line.child(cell(iv, 16., MA)).child(cell(delta, 16., INK));
            }
            line
        }
    }
}

fn inspector(sheet: &Sheet, i: usize, members: bool) -> Div {
    let body = col()
        .gap_2()
        .flex_none()
        .px_3()
        .py_3()
        .rounded(px(5.))
        .bg(rgb(PANEL));
    let title = |t: String| paragraph(&t, 13., COPPER);
    let info = |t: String| paragraph(&t, 12., INK);
    let note = |t: String| paragraph(&t, 12., MUTED);
    match sheet {
        Sheet::Breadth(o) if members => {
            let r = &o.rows[i];
            body.child(title(format!("{}   /   {}", r.instrument, r.sector)))
                .child(info(format!(
                    "Last ₹{} on {}     ·     Prior ₹{}     ·     Rank {}",
                    money(r.last_close_paise),
                    r.last_date.as_deref().unwrap_or("—"),
                    money(r.previous_close_paise),
                    r.rank.map_or_else(|| "—".into(), |v| v.to_string())
                )))
                .child(note(format!(
                    "Mapping: {}   ·   Effective {}   ·   Published {}",
                    r.source, r.effective_on, r.published_on
                )))
        }
        Sheet::Breadth(o) => {
            let r = &o.sectors[i];
            let b = &r.breadth;
            body.child(title(r.sector.clone()))
                .child(info(format!("{} missing     ·     {} stale     ·     {} without a common baseline",b.missing,b.stale,b.no_baseline)))
                .child(note("Only comparable closes count. The prior session is the latest earlier mapped date observed locally.".into()))
        }
        Sheet::Macro(rows) => {
            let r = &rows[i];
            body.child(title(format!("{}   /   {} {}", r.series, r.value, r.unit)))
                .child(info(format!(
                    "Observed {}   ·   Published {}",
                    r.observed_on, r.published_on
                )))
                .child(note(format!("Source: {}", r.source)))
        }
        Sheet::Calendar(rows) => {
            let r = &rows[i];
            body.child(title(r.title.clone()))
                .child(info(format!(
                    "Scheduled {}   ·   Announced {}   ·   {}",
                    r.event_date,
                    r.announced_on,
                    r.instrument.as_deref().unwrap_or("Market-wide")
                )))
                .child(note(format!("Source: {}   /   {}", r.source, r.event_id)))
        }
        Sheet::Filings(rows) => {
            let r = &rows[i];
            body.child(title(format!("{} to {}   ·   {:?}   ·   Filed {}",r.period_start,r.period_end,r.scope,r.filed_on)))
                .child(info(format!("Revenue {}   ·   Profit {}   ·   Debt {}   ·   Equity {}",money(r.revenue_paise),money(r.net_profit_paise),money(r.debt_paise),money(r.equity_paise))))
                .child(info(format!("Current assets {}   ·   Current liabilities {}   ·   Current ratio {}   ·   D/E {}",money(r.current_assets_paise),money(r.current_liabilities_paise),ratio(r.current_ratio),ratio(r.debt_to_equity))))
                .child(note(format!("Source: {}   ·   — = not reported or unavailable",r.source)))
        }
        Sheet::Options(chain) => {
            let r = &chain.rows[i];
            body.child(title(format!(
                "Strike ₹{}   /   Expires {}   /   Per unit",
                format_inr(r.strike_paise),
                r.expiry
            )))
            .child(contract("Call", r.call.as_ref()))
            .child(contract("Put", r.put.as_ref()))
        }
    }
}

fn contract(side: &str, c: Option<&Contract>) -> Div {
    let Some(c) = c else {
        return paragraph(&format!("{side}  /  No observation"), 12., QUIET);
    };
    let price = if let Some(mark) = c.mark_paise {
        format!("Mark ₹{}", format_inr(mark))
    } else {
        format!("Bid / ask ₹{} / {}", money(c.bid_paise), money(c.ask_paise))
    };
    let status = if let Some(g) = &c.model {
        format!(
            "IV {:.2}%    Δ {:.4}    Γ {:.5}    Θ/day {:.4}    Vega/pt {:.4}    ρ/pt {:.4}",
            g.iv_pct, g.delta, g.gamma, g.theta_per_day, g.vega_per_pct, g.rho_per_pct
        )
    } else {
        format!(
            "No estimate: {}",
            c.reason.map_or("unavailable".into(), |r| r.to_string())
        )
    };
    let amount = |v: Option<u64>| v.map_or_else(|| "—".into(), volume);
    col()
        .gap_1()
        .child(paragraph(
            &format!("{side}    {status}"),
            12.,
            if c.model.is_some() { INK } else { COPPER },
        ))
        .child(paragraph(
            &format!(
                "{}   ·   {}   ·   Spot ₹{} on {}   ·   OI {}   ·   Vol {}   ·   {}",
                c.observed_on,
                price,
                money(c.spot_paise),
                c.spot_on.as_deref().unwrap_or("—"),
                amount(c.open_interest),
                amount(c.volume),
                c.source
            ),
            11.,
            MUTED,
        ))
}
