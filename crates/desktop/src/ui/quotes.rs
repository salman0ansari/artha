//! A separate snapshot sheet. Receipt time is from the user's computer,
//! never a substitute for the (unavailable) exchange trade timestamp.
use super::*;
use crate::quotes::{MAX_KEYS, QuoteView, Status};
use artha_sources::{LtpQuote, LtpSnapshot};

fn notice(title: &str, detail: &str, color: u32) -> Div {
    col()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap_3()
        .border_1()
        .border_color(rgb(EDGE))
        .rounded(px(6.))
        .child(label(title, 18., color))
        .child(label(detail, 13., MUTED))
}

fn cells(quote: Option<&LtpQuote>) -> [(String, u32); 5] {
    let Some(q) = quote else {
        return [
            ("Missing".into(), COPPER),
            ("—".into(), QUIET),
            ("—".into(), QUIET),
            ("—".into(), QUIET),
            ("—".into(), QUIET),
        ];
    };
    let last = q.last_price_paise;
    let close = q.previous_close_paise;
    let change = (close > 0).then(|| (last - close) as f64 / close as f64 * 100.);
    [
        (format_inr(last), INK),
        (format_inr(close), MUTED),
        (percent(change), movement(change)),
        (volume(q.last_quantity), INK),
        (volume(q.volume), INK),
    ]
}

fn table(keys: &str, snapshot: &LtpSnapshot, receipt: &str) -> Div {
    let n = snapshot.rows.len();
    let missing = snapshot.missing_keys.len();
    let summary = row()
        .justify_between()
        .flex_none()
        .child(number(
            format!("Received  {receipt}  ·  Computer clock"),
            12.,
            MUTED,
        ))
        .child(label(
            format!("{n} of {} quoted   /   {missing} missing", n + missing),
            12.,
            if missing == 0 { MUTED } else { COPPER },
        ));
    let rows: Vec<_> = keys
        .split(',')
        .map(|key| {
            let quote = snapshot.rows.iter().find(|q| q.instrument_key == key);
            (key, cells(quote))
        })
        .collect();
    // Keep all digits visible, including unusually large lot sizes/volumes.
    let mut widths = [110., 110., 100., 100., 110.];
    for (_, values) in &rows {
        for (width, (text, _)) in widths.iter_mut().zip(values) {
            *width = f32::max(*width, text.len() as f32 * 8. + 18.);
        }
    }
    let columns = [
        "Last trade (₹)",
        "Prev close (₹)",
        "Change",
        "Last qty",
        "Volume",
    ];
    let head = row()
        .h(px(34.))
        .flex_none()
        .bg(rgb(PANEL))
        .child(label("Instrument key", 12., MUTED).flex_1().px_3())
        .children(
            columns
                .into_iter()
                .zip(widths)
                .map(|(title, width)| label(title, 12., MUTED).w(px(width)).text_right().px_2()),
        );
    let sheet = col()
        .min_w(px(190. + widths.iter().sum::<f32>()))
        .flex_none()
        .child(head)
        .children(rows.into_iter().map(|(key, values)| {
            row()
                .h(px(40.))
                .flex_none()
                .border_b_1()
                .border_color(rgb(GRID))
                .hover(|s| s.bg(rgb(PANEL)))
                .child(number(key, 13., INK).flex_1().px_3())
                .children(
                    values
                        .into_iter()
                        .zip(widths)
                        .map(|((text, color), width)| {
                            number(text, 13., color).w(px(width)).text_right().px_2()
                        }),
                )
        }));
    col().flex_1().min_h_0().gap_3().child(summary).child(
        col()
            .id("quote-rows")
            .flex_1()
            .min_h_0()
            .overflow_scroll()
            .child(sheet),
    )
}

impl Desk {
    pub(super) fn quote_panel(&self, view: &QuoteView, cx: &Context<Self>) -> Div {
        let empty = view.keys.is_empty();
        let busy = self.quote_gate.busy();
        let title = row()
            .flex_none()
            .justify_between()
            .child(label("Equity quotes", 24., INK).font_family(SERIF))
            .child(label(
                "Trade time and market status unknown. Prices may be stale.",
                12.,
                COPPER,
            ));
        let input = row()
            .id("quote-keys")
            .flex_1()
            .min_w_0()
            .min_h(px(38.))
            .px_3()
            .py_2()
            .cursor(CursorStyle::IBeam)
            .rounded(px(5.))
            .border_1()
            .border_color(rgb(COPPER))
            .bg(rgb(PANEL))
            .on_click(cx.listener(|d, _, _, cx| d.action(Action::QuoteKeys, cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .font_family(MONO)
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(rgb(if empty { MUTED } else { INK }))
                    .when(view.replace && !empty, |s| s.bg(rgb(TINT)))
                    .child(if empty {
                        "NSE_EQ|<ISIN>, BSE_EQ|<ISIN>".to_owned()
                    } else {
                        view.keys.replace(',', ", ")
                    }),
            );
        let controls = row()
            .flex_none()
            .gap_3()
            .child(input)
            .child(button(
                "quote-clear",
                "Clear",
                Action::Clear,
                Tone::Quiet,
                cx,
            ))
            .child(button(
                "quote-fetch",
                if busy {
                    "Requesting…"
                } else {
                    "Fetch quotes"
                },
                Action::Refresh,
                if empty || busy {
                    Tone::Disabled
                } else {
                    Tone::Primary
                },
                cx,
            ));
        let content = match &view.status {
            Status::Received { snapshot, receipt } => table(&view.keys, snapshot, receipt),
            Status::Pending => notice(
                "Requesting one snapshot…",
                "Leaving this tab or editing the keys discards the response.",
                COPPER,
            ),
            Status::Failed(message) => notice("No snapshot", message, DOWN),
            Status::Idle if busy => notice(
                "Waiting for the previous request to finish",
                "Its response will be discarded. Fetch the new keys when ready.",
                MUTED,
            ),
            Status::Idle if !empty => notice(
                "Review the keys before fetching",
                "Fetch quotes or press Enter to request one snapshot. Editing or leaving clears the result.",
                INK,
            ),
            Status::Idle => notice(
                "Enter keys to start",
                "Use keys from your Upstox instrument file. Set ARTHA_UPSTOX_ACCESS_TOKEN privately before launch.",
                INK,
            ),
        };
        col()
            .flex_1()
            .min_h_0()
            .px_6()
            .py_4()
            .gap_4()
            .child(title)
            .child(col().gap_2().flex_none()
                .child(label(format!("Upstox instrument keys   /   Up to {MAX_KEYS}, separated by commas   /   Never paste a token here"), 12., MUTED))
                .child(controls)
                .child(label("Fetch sends these keys to Upstox once. Quotes stay in memory and never update charts or holdings.", 12., MUTED)))
            .child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_trade_and_close_separately_without_inventing_missing_prices() {
        let quote = LtpQuote {
            instrument_key: "NSE_EQ|INZ000000001".into(),
            last_price_paise: 10125,
            previous_close_paise: 10000,
            last_quantity: 5,
            volume: 12345678,
        };
        let prices = cells(Some(&quote));
        assert_eq!(
            prices.map(|cell| cell.0),
            ["101.25", "100.00", "+1.25%", "5", "1,23,45,678"]
        );
        assert_eq!(
            cells(None).map(|cell| cell.0),
            ["Missing", "—", "—", "—", "—"]
        );
    }
}
