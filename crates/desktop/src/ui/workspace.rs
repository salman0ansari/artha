//! Keep ledger and report controls distinct. The private book cannot be
//! exported from here; the Markdown pane shows only one chart observation.
use super::*;
use crate::{
    research::page_size,
    workspace::{BookView, ReportView},
};

fn note(text: impl Into<String>, color: u32) -> Div {
    div()
        .text_size(px(12.))
        .line_height(px(18.))
        .text_color(rgb(color))
        .child(text.into())
}

fn money(value: Option<i64>) -> String {
    value.map_or_else(|| "—".into(), format_inr)
}

fn profit(value: Option<i64>) -> u32 {
    match value {
        Some(n) if n > 0 => UP,
        Some(n) if n < 0 => DOWN,
        _ => INK,
    }
}

impl Desk {
    pub(super) fn workspace_pane(
        &self,
        pane: &Pane,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        match pane {
            #[cfg(feature = "upstox")]
            Pane::Quotes(view) => self.quote_panel(view, cx),
            Pane::Lab(view) => self.lab_panel(view, width, height, cx),
            Pane::Ledger(view) => self.ledger(view, page_size(height), cx),
            Pane::Report(view) => self.report(view, cx),
        }
    }

    fn ledger(&self, view: &BookView, page: usize, cx: &Context<Self>) -> Div {
        let paper = view.book == Book::Paper;
        let heading = "Holdings";
        let tabs = row()
            .gap_1()
            .child(button(
                "manual",
                "Portfolio",
                Action::Book(Book::Portfolio),
                choice(!paper),
                cx,
            ))
            .child(button(
                "paper",
                "Paper",
                Action::Book(Book::Paper),
                choice(paper),
                cx,
            ));
        let title = row()
            .justify_between()
            .flex_none()
            .child(
                row()
                    .gap_4()
                    .child(label(heading, 24., INK).font_family(SERIF))
                    .child(rule())
                    .child(tabs),
            )
            .when(view.requested, |s| {
                s.child(button(
                    "read-again",
                    "Reload book",
                    Action::ReadBook,
                    if self.loading {
                        Tone::Disabled
                    } else {
                        Tone::Secondary
                    },
                    cx,
                ))
            });
        let mut body = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_3()
            .px_6()
            .py_4()
            .child(title)
            .child(
                label(
                    if paper {
                        "Hypothetical entries only   /   No order routing"
                    } else {
                        "Manually recorded holdings   /   Not a broker connection"
                    },
                    12.,
                    MUTED,
                )
                .flex_none(),
            );
        let Some(summary) = &view.summary else {
            let (title, detail) = if self.loading {
                (
                    "Reading book…",
                    "Checking open positions against dated local closes.",
                )
            } else if let Some(error) = &self.error {
                ("Unable to read the book", error.as_str())
            } else if view.requested {
                (
                    "No ledger beside this workspace",
                    "Use the Artha CLI to record entries first. No ledger was created.",
                )
            } else {
                (
                    "This book is private",
                    "Read the selected book from the existing .ledger.sqlite3 file beside this workspace. Artha will not create a ledger, record entries or include holdings in chart reports.",
                )
            };
            return body.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_4()
                    .border_1()
                    .border_color(rgb(EDGE))
                    .rounded(px(6.))
                    .child(label(title, 19., INK))
                    .child(note(detail, MUTED).max_w(px(495.)))
                    .when(!self.loading && !view.requested, |s| {
                        s.child(button(
                            "read-ledger",
                            "Read local ledger",
                            Action::ReadBook,
                            Tone::Primary,
                            cx,
                        ))
                    }),
            );
        };
        let marks = &summary.marks;
        let missing = summary.missing + summary.stale + summary.withheld;
        let n = marks.positions.len();
        let metrics = [
            ("Cash", Some(summary.cash), INK),
            ("Market value", marks.market_value_paise, INK),
            ("Equity", marks.equity_paise, INK),
            (
                "Realized P&L",
                Some(summary.realized),
                profit(Some(summary.realized)),
            ),
            (
                "Unrealized P&L",
                marks.unrealized_paise,
                profit(marks.unrealized_paise),
            ),
            (
                "Total P&L",
                marks.total_pnl_paise,
                profit(marks.total_pnl_paise),
            ),
        ];
        let values = row()
            .flex_none()
            .gap_3()
            .py_3()
            .border_t_1()
            .border_b_1()
            .border_color(rgb(EDGE))
            .children(metrics.map(|(title, value, color)| {
                col()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(label(title, 11., MUTED))
                    .child(
                        number(
                            value.map_or_else(|| "Unavailable".into(), format_inr),
                            15.,
                            if value.is_none() { QUIET } else { color },
                        )
                        .truncate(),
                    )
            }));
        let mut caption = format!(
            "Last ledger entry  {}     ·     Net deposits  ₹{}     ·     {} of {} marked     ·     {} missing     ·     {} stale",
            summary.last_date.as_deref().unwrap_or("—"),
            format_inr(summary.deposits),
            n - missing,
            n,
            summary.missing,
            summary.stale
        );
        if summary.withheld > 0 {
            caption.push_str(&format!(
                "     ·     {} withheld from simulation",
                summary.withheld
            ));
        }
        body = body
            .child(values)
            .child(note(caption, if missing == 0 { MUTED } else { COPPER }).flex_none());
        if n == 0 {
            return body.child(label("No open positions in this book", 16., MUTED).pt_5());
        }
        let columns = [
            ("Instrument", 20.),
            ("Qty", 8.),
            ("FIFO cost", 15.),
            ("Close", 12.),
            ("Observed", 14.),
            ("Value", 15.),
            ("Open P&L", 16.),
        ];
        let start = view.at / page * page;
        let end = (start + page).min(n);
        let mut table = col().flex_none().child(row().h(px(27.)).children(
            columns.map(|(title, width)| label(title, 11., QUIET).w(relative(width / 100.)).px_2()),
        ));
        for (i, p) in marks.positions.iter().enumerate().take(end).skip(start) {
            let active = i == view.at;
            let entries = [
                (p.instrument.clone(), if active { COPPER } else { INK }),
                (p.quantity.to_string(), INK),
                (format_inr(p.cost_paise), INK),
                (money(p.close_paise), MUTED),
                (
                    p.close_date.clone().unwrap_or_else(|| "Missing".into()),
                    if p.market_value_paise.is_none() {
                        COPPER
                    } else {
                        MUTED
                    },
                ),
                (money(p.market_value_paise), INK),
                (money(p.unrealized_paise), profit(p.unrealized_paise)),
            ];
            table = table.child(
                row()
                    .id(("holding", i))
                    .h(px(35.))
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(GRID))
                    .cursor_pointer()
                    .when(active, |s| s.bg(rgb(TINT)))
                    .when(!active, |s| s.hover(|s| s.bg(rgb(PANEL))))
                    .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Inspect(i), cx)))
                    .children(entries.into_iter().zip(columns).map(
                        |((value, color), (_, width))| {
                            number(value, 12., color)
                                .w(relative(width / 100.))
                                .px_2()
                                .truncate()
                        },
                    )),
            );
        }
        let p = &marks.positions[view.at];
        let why = match (p.close_date.as_deref(), p.market_value_paise) {
            (None, _) => "No close in this workspace.",
            (_, None) => "Stale: this close predates the last ledger entry and is excluded.",
            _ => "Marked at the most recent local close.",
        };
        let nav = row()
            .justify_between()
            .flex_none()
            .child(number(format!("{}–{end} of {n}", start + 1), 11., MUTED))
            .child(
                row()
                    .gap_2()
                    .child(button(
                        "previous-pos",
                        "Previous",
                        Action::Inspect(start.saturating_sub(page)),
                        if start > 0 {
                            Tone::Secondary
                        } else {
                            Tone::Disabled
                        },
                        cx,
                    ))
                    .child(button(
                        "next-pos",
                        "Next",
                        Action::Inspect(end),
                        if end < n {
                            Tone::Secondary
                        } else {
                            Tone::Disabled
                        },
                        cx,
                    )),
            );
        let explanation = if missing == 0 {
            "Marks can have different dates. Values are in INR using whole shares and FIFO costs."
        } else {
            "Missing or stale closes leave market value, equity, unrealized P&L and total P&L unavailable."
        };
        let detail = col()
            .flex_none()
            .bg(rgb(PANEL))
            .p_3()
            .gap_1()
            .rounded(px(5.))
            .child(note(
                format!(
                    "{}   ·   Qty {}   ·   FIFO cost ₹{}   ·   {why}",
                    p.instrument,
                    p.quantity,
                    format_inr(p.cost_paise)
                ),
                INK,
            ))
            .child(note(explanation, MUTED));
        body.child(
            col()
                .id(("holdings", paper as usize))
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap_2()
                .child(table)
                .child(nav)
                .child(detail),
        )
    }

    fn report(&self, view: &ReportView, cx: &Context<Self>) -> Div {
        let bar = &self.data.bars[view.index];
        let busy = self.loading || self.picking;
        let left = view.index > 0 && !busy;
        let right = view.index + 1 < self.data.bars.len() && !busy;
        let date_controls = row()
            .gap_3()
            .child(button(
                "previous-date",
                "Previous",
                Action::ReportAt(view.index.saturating_sub(1)),
                if left {
                    Tone::Secondary
                } else {
                    Tone::Disabled
                },
                cx,
            ))
            .child(number(&bar.date, 13., COPPER))
            .child(button(
                "next-date",
                "Next",
                Action::ReportAt(view.index + 1),
                if right {
                    Tone::Secondary
                } else {
                    Tone::Disabled
                },
                cx,
            ));
        let mut preview = col()
            .id("markdown")
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .bg(rgb(PANEL))
            .p_4()
            .rounded(px(5.));
        if let Some(text) = &view.preview {
            preview = preview.child(
                div()
                    .text_size(px(12.))
                    .font_family(MONO)
                    .line_height(px(19.))
                    .child(text.markdown.clone()),
            );
        } else if let Some(error) = &self.error {
            preview = preview.child(note(error, DOWN));
        } else if self.loading {
            preview = preview.child(note("Preparing the dated observation…", MUTED));
        }
        let path = col()
            .id("path-input")
            .flex_none()
            .min_h(px(58.))
            .max_h(px(162.))
            .overflow_y_scroll()
            .p_2()
            .border_1()
            .rounded(px(4.))
            .border_color(rgb(if view.replace { COPPER } else { EDGE }))
            .bg(rgb(PANEL))
            .cursor(CursorStyle::IBeam)
            .on_click(cx.listener(|d, _, _, cx| d.action(Action::Filename, cx)))
            .child(if view.destination.is_empty() {
                note("Type or paste the full path to a new .md file", QUIET)
            } else {
                note(&view.destination, INK)
                    .font_family(MONO)
                    .when(view.replace, |s| s.bg(rgb(TINT)))
            });
        let mut save = col().id("report-settings").flex_none().w(px(292.)).min_h_0().overflow_y_scroll().gap_3().pl_1()
            .child(label("Save a new report",18.,INK))
            .child(note("Check the exact Markdown and source labels before exporting. No ledger data, trades or chart settings are included.",MUTED))
            .child(row().justify_between()
                .child(label("Destination",12.,MUTED))
                .child(button("pick-report","Choose path…",Action::Open,if busy || view.preview.is_none() {Tone::Disabled}else{Tone::Secondary},cx)))
            .child(path)
            .child(button("export-report","Export Markdown",Action::Export,if !busy && view.ready() {Tone::Primary}else{Tone::Disabled},cx))
            .child(note("Plaintext. Pick a private folder. Existing files are never replaced.",MUTED));
        if let Some(error) = &self.error {
            save = save.child(note(error, DOWN));
        } else if view.saved {
            save = save.child(note("Created the report at the selected path.", UP));
        } else if self.picking {
            save = save.child(note("Choose a new .md file…", COPPER));
        }
        col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p_5()
            .gap_4()
            .child(
                row()
                    .justify_between()
                    .flex_none()
                    .child(
                        label(format!("Chart report   /   {}", bar.instrument), 20., INK)
                            .truncate(),
                    )
                    .child(date_controls)
                    .child(button(
                        "back-chart",
                        "Back to chart",
                        Action::Panel(None),
                        if busy { Tone::Disabled } else { Tone::Quiet },
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .gap_5()
                    .child(preview)
                    .child(save),
            )
    }
}
