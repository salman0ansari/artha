use super::*;
use artha_research::{Event, EventKind};
use chrono::{Datelike, NaiveDate};

struct Month {
    first: NaiveDate,
    start: usize,
    end: usize,
    // Each date links to its first scheduled item in the filtered agenda.
    days: [Option<(usize, usize)>; 31],
}

impl Month {
    fn for_date(iso: &str, events: &[Event]) -> Option<Self> {
        let first = NaiveDate::parse_from_str(iso, "%Y-%m-%d")
            .ok()?
            .with_day(1)?;
        let key = iso.get(..7)?;
        let start = events.partition_point(|event| &event.event_date[..7] < key);
        let end = events.partition_point(|event| &event.event_date[..7] <= key);
        let mut days = [None; 31];
        for (index, event) in events.iter().enumerate().take(end).skip(start) {
            let day = event.event_date[8..10].parse::<usize>().ok()?;
            let item = days.get_mut(day.checked_sub(1)?)?.get_or_insert((index, 0));
            item.1 += 1;
        }
        Some(Self {
            first,
            start,
            end,
            days,
        })
    }

    fn day(&self, slot: usize) -> Option<NaiveDate> {
        let shift = self.first.weekday().num_days_from_monday() as usize;
        let day = slot.checked_sub(shift)? + 1;
        self.first.with_day(day as u32)
    }
}

fn kind_color(kind: EventKind) -> u32 {
    match kind {
        EventKind::Earnings => BLUE,
        EventKind::Macro | EventKind::Policy => LILAC,
        EventKind::Corporate => MUTED,
        _ => COPPER,
    }
}

impl Desk {
    pub(super) fn agenda(
        &self,
        events: &[Event],
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let state = &self.explorer;
        let filter = state.form().calendar;
        let current = events.get(state.at);
        let as_of = state.form().value(Field::AsOf);
        let through = state.form().value(Field::Through);
        let selected_date = current.map_or(as_of, |e| e.event_date.as_str());
        let page = crate::research::page_size(height);
        let start = state.at / page * page;
        let end = (start + page).min(events.len());
        let compact = width < 1180.;
        let tabs = row()
            .px_3()
            .gap_1()
            .h(px(39.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(EDGE))
            .children(filter.choices().iter().map(|&(label, kind)| {
                item(
                    label,
                    label,
                    BoardCommand::Filter(crate::desk::board::CalendarFilter { kind, ..filter }),
                    kind == filter.kind,
                    cx,
                )
            }))
            .child(spacer())
            .child(caption(format!("{} scheduled", events.len())));
        let scope = if filter.watch {
            "Watchlist"
        } else {
            "All issuers & market"
        };
        let title = strip("Schedule")
            .child(caption(scope))
            .child(spacer())
            .when(start > 0, |s| {
                s.child(tiny(
                    "agenda-prev",
                    "← Previous",
                    Action::Inspect(start.saturating_sub(page)),
                    false,
                    cx,
                ))
            })
            .when(!events.is_empty(), |s| {
                s.child(caption(format!("{}–{end} of {}", start + 1, events.len())))
            })
            .when(end < events.len(), |s| {
                s.child(tiny(
                    "agenda-next",
                    "Next →",
                    Action::Inspect(end),
                    false,
                    cx,
                ))
            });
        let header = row()
            .h(px(28.))
            .px_3()
            .gap_3()
            .bg(rgb(PANEL))
            .flex_none()
            .child(caption("DATE  /  IST").w(px(90.)))
            .child(caption("KIND").w(px(85.)))
            .child(caption("INSTRUMENT").w(px(if compact { 100. } else { 132. })))
            .child(caption("EVENT").min_w_0().flex_1())
            .when(!compact, |s| s.child(caption("ANNOUNCED").w(px(92.))));
        let mut table = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .border_r_1()
            .border_color(rgb(EDGE))
            .child(title)
            .child(header);
        if events.is_empty() {
            let detail = if filter.watch {
                "This filter includes only scheduled issuer events on your Default watchlist. Use Space on the desk to watch a ticker, or choose All events for market releases."
            } else {
                "Check the event type, publication cutoff and schedule end date. No later announcement is included."
            };
            table = table.child(guide("No matching events", detail));
        }
        for (i, event) in events.iter().enumerate().take(end).skip(start) {
            let active = state.at == i;
            let line = row()
                .id(("event-row", i))
                .flex_none()
                .px_3()
                .gap_3()
                .h(px(40.))
                .cursor_pointer()
                .border_b_1()
                .border_color(rgb(GRID))
                .when(active, |s| s.bg(rgb(FOCUS)))
                .hover(|s| s.bg(rgb(HOVER)))
                .on_click(cx.listener(move |d, _, _, cx| d.action(Action::Inspect(i), cx)))
                .child(
                    number(
                        date(&event.event_date, true),
                        12.,
                        if active { COPPER } else { INK },
                    )
                    .w(px(90.)),
                )
                .child(label(format!("{:?}", event.kind), 12., kind_color(event.kind)).w(px(85.)))
                .child(
                    number(
                        event.instrument.as_deref().unwrap_or("Market-wide"),
                        12.,
                        MUTED,
                    )
                    .w(px(if compact { 100. } else { 132. }))
                    .truncate(),
                )
                .child(label(&event.title, 13., INK).flex_1().min_w_0().truncate())
                .when(!compact, |s| {
                    s.child(number(date(&event.announced_on, true), 12., MUTED).w(px(92.)))
                });
            table = table.child(line);
        }
        if let Some(event) = current {
            let detail = col()
                .bg(rgb(PANEL))
                .p_3()
                .gap_2()
                .flex_none()
                .child(
                    row()
                        .gap_3()
                        .child(number(
                            event.instrument.as_deref().unwrap_or("Market-wide"),
                            13.,
                            COPPER,
                        ))
                        .child(rule())
                        .child(label(
                            format!("{:?}", event.kind),
                            12.,
                            kind_color(event.kind),
                        ))
                        .child(spacer())
                        .when(self.board_symbol().is_some(), |s| {
                            s.child(item(
                                "event-open",
                                "Open chart  G",
                                BoardCommand::OpenChart,
                                false,
                                cx,
                            ))
                        }),
                )
                .child(text_block(&event.title, 17., INK))
                .child(
                    row()
                        .gap_2()
                        .child(caption("Scheduled"))
                        .child(number(date(&event.event_date, true), 12., INK))
                        .child(rule())
                        .child(caption("Announced"))
                        .child(number(date(&event.announced_on, true), 12., MUTED)),
                )
                .child(text_block(
                    format!("{}   /   {}", event.source, event.event_id),
                    12.,
                    MUTED,
                ));
            table = table.child(detail);
        }
        let notes = text_block(format!("Known by {} IST. Revisions replace earlier dates; cancelled events are omitted. This schedule through {} does not confirm releases.",date(as_of,true),date(through,true)),12.,QUIET).px_3().py_3();
        let mut calendar = col()
            .w(px((width * 0.32).clamp(302., 470.)))
            .flex_none()
            .min_h_0();
        if let Some(month) = Month::for_date(selected_date, events) {
            calendar = calendar.child(self.month_grid(&month, current, events.len(), height, cx));
        }
        calendar = calendar.child(notes);
        let body = div().flex().flex_none().child(table).child(calendar);
        col().flex_1().min_h_0().child(tabs).child(
            col()
                .id("calendar-scroll")
                .min_h_0()
                .flex_1()
                .overflow_y_scroll()
                .child(body),
        )
    }

    fn month_grid(
        &self,
        month: &Month,
        current: Option<&Event>,
        total: usize,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let head = strip(&month.first.format("%B %Y").to_string())
            .child(caption(format!("{} items", month.end - month.start)))
            .child(spacer())
            .when(month.start > 0, |s| {
                s.child(tiny(
                    "previous-month",
                    "←",
                    Action::Inspect(month.start.saturating_sub(1)),
                    false,
                    cx,
                ))
            })
            .when(month.end < total, |s| {
                s.child(tiny(
                    "next-month",
                    "→",
                    Action::Inspect(month.end),
                    false,
                    cx,
                ))
            });
        let days = row().h(px(28.)).flex_none().bg(rgb(PANEL)).children(
            ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
                .map(|day| caption(day).text_center().flex_1()),
        );
        let form = self.explorer.form();
        let mut month_view = col().flex_none().child(head).child(days);
        for week in 0..6 {
            let mut line = row()
                .flex_none()
                .h(px(((height - 414.) / 6.).clamp(37., 60.)));
            for n in week * 7..week * 7 + 7 {
                let cell = col()
                    .flex_1()
                    .h_full()
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .border_r_1()
                    .border_b_1()
                    .border_color(rgb(GRID));
                if let Some(day) = month.day(n) {
                    let iso = day.to_string();
                    let in_range = (form.value(Field::AsOf)..=form.value(Field::Through))
                        .contains(&iso.as_str());
                    let active = current.is_some_and(|ev| ev.event_date == iso);
                    let text = day.day().to_string();
                    if let Some((index, count)) = month.days[day.day0() as usize] {
                        line = line.child(
                            cell.id(("agenda-date", n))
                                .cursor_pointer()
                                .bg(rgb(if active { TINT } else { FOCUS }))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    d.action(Action::Inspect(index), cx)
                                }))
                                .child(number(text, 13., if active { COPPER } else { INK }))
                                .when(count == 1, |s| {
                                    s.child(div().h(px(3.)).w(px(10.)).bg(rgb(if active {
                                        COPPER
                                    } else {
                                        BLUE
                                    })))
                                })
                                .when(count > 1, |s| {
                                    s.child(number(format!("{count}×"), 10., BLUE))
                                }),
                        );
                    } else {
                        line = line.child(cell.child(number(
                            text,
                            12.,
                            if in_range { MUTED } else { 0x506075 },
                        )));
                    }
                } else {
                    line = line.child(cell);
                }
            }
            month_view = month_view.child(line);
        }
        month_view.child(
            row()
                .h(px(34.))
                .px_3()
                .gap_2()
                .flex_none()
                .child(div().h(px(3.)).w(px(10.)).bg(rgb(BLUE)))
                .child(caption("Scheduled"))
                .child(rule())
                .child(caption("Arrows jump to months with events")),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example(when: &str) -> Event {
        Event {
            event_id: "event".into(),
            announced_on: "2024-01-01".into(),
            event_date: when.into(),
            kind: EventKind::Macro,
            instrument: None,
            title: "Release".into(),
            source: "Example".into(),
        }
    }

    #[test]
    fn month_uses_monday_columns_and_groups_duplicate_leap_day_events() {
        let events = [
            example("2024-01-31"),
            example("2024-02-29"),
            example("2024-02-29"),
            example("2024-03-01"),
        ];
        let m = Month::for_date("2024-02-29", &events).unwrap();
        assert_eq!((m.start, m.end), (1, 3));
        assert_eq!(m.days[28], Some((1, 2)));
        assert!(m.day(2).is_none());
        assert_eq!(m.day(3).unwrap().day(), 1);
        assert_eq!(m.day(31).unwrap().day(), 29);
        assert!(m.day(32).is_none());
        assert!(Month::for_date("2023-02-29", &events).is_none());
    }
}
