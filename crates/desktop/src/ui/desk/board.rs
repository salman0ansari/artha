//! Dense full-width boards; keep the source, edit and as-of controls present
//! even when data is missing or validation has failed.
mod agenda;
mod market;

use super::*;
use crate::{
    desk::board::{Command as BoardCommand, List, Market},
    research::{Field, Sheet},
};

fn text_block(value: impl Into<String>, size: f32, ink: u32) -> Div {
    div()
        .text_size(px(size))
        .line_height(px(size + 6.))
        .text_color(rgb(ink))
        .child(value.into())
}

fn guide(title: &str, detail: &str) -> Div {
    col()
        .flex_none()
        .p_4()
        .gap_2()
        .child(label(title, 15., INK).font_weight(FontWeight::SEMIBOLD))
        .child(text_block(detail, 13., MUTED))
}

fn item(
    id: &'static str,
    name: &'static str,
    cmd: BoardCommand,
    active: bool,
    cx: &Context<Desk>,
) -> impl IntoElement {
    tiny(id, name, Action::Board(cmd), active, cx)
}

impl Desk {
    pub(super) fn board_field(&self, field: Field, cx: &Context<Self>) -> Div {
        let state = &self.explorer;
        let value = state.form().value(field);
        let editing = state.field == Some(field);
        let selected = editing && state.replace && !value.is_empty();
        let content = if value.is_empty() {
            field.placeholder()
        } else {
            value
        };
        let input = row()
            .id(field.label())
            .h(px(26.))
            .w(px(if matches!(field, Field::FromUtc | Field::ThroughUtc) {
                174.
            } else {
                104.
            }))
            .px_2()
            .gap_1()
            .cursor(CursorStyle::IBeam)
            .bg(rgb(BASE))
            .border_1()
            .border_color(rgb(if editing { COPPER } else { EDGE }))
            .hover(|s| s.border_color(rgb(BLUE)))
            .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Focus(field), cx)))
            .child(
                number(content, 12., if value.is_empty() { QUIET } else { INK })
                    .when(selected, |s| s.bg(rgb(0x5d452e)))
                    .truncate(),
            )
            .when(editing && !selected, |s| {
                s.child(div().h(px(14.)).w(px(1.)).bg(rgb(COPPER)))
            });
        row().gap_2().child(caption(field.label())).child(input)
    }

    pub(in crate::ui) fn board(
        &self,
        panel: Panel,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.explorer;
        let form = state.form();
        let market = panel == Panel::Movers;
        let tabs = if market {
            [
                (Panel::Movers, "Movers"),
                (Panel::Breadth, "Breadth"),
                (Panel::Macro, "Macro & flows"),
            ]
        } else {
            [
                (Panel::Filings, "Filings"),
                (Panel::Calendar, "Calendar"),
                (Panel::Options, "Options"),
            ]
        };
        let title = row()
            .h(px(42.))
            .px_3()
            .gap_2()
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .child(
                label(if market { "Market" } else { "Research" }, 14., INK)
                    .font_weight(FontWeight::SEMIBOLD),
            )
            .child(rule())
            .children(
                tabs.map(|(p, name)| tiny(name, name, Action::Panel(Some(p)), p == panel, cx)),
            )
            .when(market, |s| {
                s.child(tiny(
                    "market-screens",
                    "Screens",
                    Action::Screens(crate::desk::screens::Command::Open),
                    false,
                    cx,
                ))
                .child(tiny(
                    "crypto-board",
                    "Crypto spot",
                    Action::Panel(Some(Panel::Crypto)),
                    false,
                    cx,
                ))
            })
            .child(spacer())
            .when(self.view.demo, |s| s.child(caption("Synthetic demo")))
            .when(!self.view.demo, |s| {
                s.when_some(
                    form.path.as_deref().and_then(|p| p.file_name()),
                    |s, name| s.child(caption(name.to_string_lossy()).max_w(px(200.))),
                )
                .child(tiny(
                    "board-source",
                    if market {
                        "Sectors CSV"
                    } else {
                        "Calendar CSV"
                    },
                    Action::Open,
                    false,
                    cx,
                ))
                .when(form.path.is_some(), |s| {
                    s.child(tiny("board-clear", "Unlink", Action::Forget, false, cx))
                })
            });
        let dates = row()
            .h(px(40.))
            .px_3()
            .gap_3()
            .flex_none()
            .bg(rgb(STRIP))
            .border_b_1()
            .border_color(rgb(EDGE))
            .children(
                panel
                    .fields()
                    .iter()
                    .map(|&field| self.board_field(field, cx)),
            )
            .child(tiny(
                "apply-board",
                "Apply",
                Action::Refresh,
                state.field.is_some(),
                cx,
            ))
            .child(spacer())
            .when(market, |s| {
                s.child(caption("Daily closes   /   INR   /   IST"))
            })
            .when(!market, |s| {
                let filter = form.calendar;
                let scope = |watch| {
                    if filter.watch == watch {
                        filter
                    } else {
                        filter.toggle_scope()
                    }
                };
                s.child(caption("Scope"))
                    .child(item(
                        "calendar-everyone",
                        "All events",
                        BoardCommand::Filter(scope(false)),
                        !filter.watch,
                        cx,
                    ))
                    .child(item(
                        "calendar-watch",
                        "Watchlist",
                        BoardCommand::Filter(scope(true)),
                        filter.watch,
                        cx,
                    ))
            });
        let body = match state.sheet.as_ref() {
            Some(Sheet::Movers(market)) => self.market_board(market, width, height, cx),
            Some(Sheet::Calendar(rows)) => self.agenda(rows, width, height, cx),
            _ if self.loading => guide(
                "Reading local data…",
                "Checking source, dates and revisions.",
            ),
            _ if self.error.is_some() => guide(
                "Cannot read this view",
                self.error.as_deref().unwrap_or_default(),
            ),
            _ if !self.view.demo && form.path.is_none() => {
                if market {
                    guide(
                        "Link a sector mapping CSV",
                        "Choose Sectors CSV or drop the mapping here. Rankings use locally imported prices, not a live market feed.",
                    )
                } else {
                    guide(
                        "Link an event calendar CSV",
                        "Choose Calendar CSV or drop the file here. Enter the inclusive publication cutoff and schedule end date, then press Enter.",
                    )
                }
            }
            _ => guide(
                "Choose dates",
                "Enter YYYY-MM-DD and press Enter or Apply. Dates are inclusive, end of day in India.",
            ),
        };
        col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .child(title)
            .child(dates)
            .child(body)
    }
}
