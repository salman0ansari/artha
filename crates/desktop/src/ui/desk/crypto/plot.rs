//! A fixed number of columns per observed candle. A missing run occupies one
//! marked break; no line traverses it and no candle is painted in the break.
use super::*;
use gpui::{Bounds, PathBuilder, canvas, fill, point, size};
use std::rc::Rc;

pub(super) struct Frame {
    bars: Vec<Candle>,
    slots: Vec<usize>,
    count: usize,
    low: u128,
    high: u128,
    peak: u128,
}

pub(super) fn atoms(value: u128) -> String {
    let whole = value / Decimal::SCALE;
    let fraction = value % Decimal::SCALE;
    if fraction == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{}", format!("{fraction:08}").trim_end_matches('0'))
    }
}

impl Frame {
    fn new(rows: &[Candle]) -> Self {
        let mut count = 0;
        let mut slots = Vec::with_capacity(rows.len());
        for (i, bar) in rows.iter().enumerate() {
            if i > 0 && bar.missing_before > 0 {
                count += 1;
            }
            slots.push(count);
            count += 1;
        }
        let low = rows.iter().map(|b| b.low.atoms()).min().unwrap_or_default();
        let high = rows
            .iter()
            .map(|b| b.high.atoms())
            .max()
            .unwrap_or_default();
        let peak = rows
            .iter()
            .map(|b| b.volume.atoms())
            .max()
            .unwrap_or_default()
            .max(1);
        Self {
            bars: rows.to_vec(),
            slots,
            count,
            low,
            high,
            peak,
        }
    }

    fn price(&self, value: Decimal) -> f32 {
        if self.low == self.high {
            return 0.5;
        }
        // Subtract atoms first: adjacent large quotes remain distinct even
        // when the full prices would round to the same floating-point value.
        ((self.high - value.atoms()) as f64 / (self.high - self.low) as f64) as f32
    }

    fn ticks(&self) -> [String; 5] {
        let span = self.high - self.low;
        std::array::from_fn(|i| {
            let i = i as u128;
            let visible = match span {
                0 => i == 2,
                1 | 3 => i == 0 || i == 4,
                2 => i.is_multiple_of(2),
                _ => true,
            };
            if !visible {
                return String::new();
            }
            atoms(self.high - (span / 4 * i + span % 4 * i / 4))
        })
    }

    fn hit(&self, fraction: f32) -> Option<usize> {
        if !(0.0..1.0).contains(&fraction) {
            return None;
        }
        let slot = (fraction * self.count as f32) as usize;
        self.slots.binary_search(&slot).ok()
    }

    fn element(self: Rc<Self>, hit: chart::Hit, line: bool, selected: usize) -> impl IntoElement {
        canvas(
            move |bounds, _, _| hit.set((bounds.origin.x.into(), bounds.size.width.into())),
            move |bounds, _, window, _| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w < 2. || h < 20. || self.bars.is_empty() {
                    return;
                }
                let step = w / self.count as f32;
                let center = |i: usize| (self.slots[i] as f32 + 0.5) * step;
                let top = 9.;
                let bottom = (h * 0.78 - 9.).max(top + 1.);
                let y = |v: Decimal| top + (bottom - top) * self.price(v);
                let pt = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                let rect = |win: &mut Window, x: f32, y: f32, w: f32, h: f32, ink: u32| {
                    win.paint_quad(fill(Bounds::new(pt(x, y), size(px(w), px(h))), rgb(ink)))
                };
                for n in 0..5 {
                    rect(
                        window,
                        0.,
                        top + (bottom - top) * n as f32 / 4.,
                        w,
                        1.,
                        GRID,
                    );
                }
                for n in 0..=6 {
                    rect(window, (w - 1.) * n as f32 / 6., top, 1., h - top, GRID);
                }
                let mut stroke = PathBuilder::stroke(px(1.8));
                let mut segments = 0;
                for (i, b) in self.bars.iter().enumerate() {
                    let x = center(i);
                    if i > 0 && b.missing_before > 0 {
                        rect(window, x - step * 1.5, top, step, h - top, TINT);
                        rect(window, x - step - 0.5, top, 1., h - top, COPPER);
                    }
                    let width = (step * 0.63).clamp(1., 25.);
                    let rising = b.close >= b.open;
                    let ink = if rising { UP } else { DOWN };
                    let vol = h * 0.17 * (b.volume.atoms() as f64 / self.peak as f64) as f32;
                    if vol > 0. {
                        rect(
                            window,
                            x - width / 2.,
                            h - vol,
                            width,
                            vol,
                            if rising { 0x225248 } else { 0x663b40 },
                        );
                    }
                    let c = y(b.close);
                    if line {
                        if i == 0 || b.missing_before > 0 {
                            stroke.move_to(pt(x, c));
                            rect(window, x - 1.5, c - 1.5, 3., 3., BLUE);
                        } else {
                            stroke.line_to(pt(x, c));
                            segments += 1;
                        }
                    } else {
                        let open = y(b.open);
                        let high = y(b.high);
                        let low = y(b.low);
                        rect(window, x - 0.5, high, 1., (low - high).max(1.), ink);
                        rect(
                            window,
                            x - width / 2.,
                            c.min(open),
                            width,
                            (c - open).abs().max(1.5),
                            ink,
                        );
                    }
                }
                if line
                    && segments > 0
                    && let Ok(path) = stroke.build()
                {
                    window.paint_path(path, rgb(BLUE));
                }
                if let Some(b) = self.bars.get(selected) {
                    let x = center(selected);
                    let close = y(b.close);
                    rect(window, x - 0.5, top, 1., h - top, 0x81776b);
                    rect(window, 0., close, w, 1., 0x81776b);
                    rect(window, x - 3., close - 3., 6., 6., COPPER);
                }
            },
        )
        .size_full()
    }
}

impl Desk {
    pub(super) fn crypto_plot(&self, s: &Series, width: f32, cx: &Context<Self>) -> Div {
        let view = &self.explorer.crypto;
        let range = view.range(s.bars.len());
        let start = range.start;
        let bars = &s.bars[range];
        let chosen = view.hover.unwrap_or(view.cursor).saturating_sub(start);
        let frame = Rc::new(Frame::new(bars));
        let ticks = frame.ticks();
        let axis_w =
            (ticks.iter().map(|t| t.len()).max().unwrap_or(8) as f32 * 7. + 14.).clamp(96., 174.);
        let axis = col()
            .w(px(axis_w))
            .flex_none()
            .pl_2()
            .child(
                col()
                    .h(relative(0.78))
                    .justify_between()
                    .children(ticks.map(|v| number(v, 11., MUTED).truncate())),
            )
            .child(caption(format!("VOL / {}", s.base)).mt_2());
        let time_count = bars
            .len()
            .min(((width - axis_w) / 119.).floor().clamp(2., 8.) as usize);
        let dates = row()
            .h(px(30.))
            .mr(px(axis_w))
            .flex_none()
            .justify_between()
            .when(time_count == 1, |s| s.justify_center())
            .children((0..time_count).map(|i| {
                let ix = i * (bars.len() - 1) / (time_count - 1).max(1);
                let time = &bars[ix].start_utc;
                let label = if s.interval == "1d" {
                    date(&time[..10], true)
                } else if s.interval == "1s" {
                    format!("{} {}", date(&time[..10], false), &time[11..19])
                } else {
                    format!("{} {}", date(&time[..10], false), &time[11..16])
                };
                number(label, 11., QUIET)
            }));
        let trace = frame.clone();
        let click = frame.clone();
        let graph = div()
            .id("crypto-plot")
            .flex_1()
            .min_w_0()
            .h_full()
            .cursor(CursorStyle::Crosshair)
            .on_mouse_move(cx.listener(move |d, event: &gpui::MouseMoveEvent, _, cx| {
                let (origin, w) = d.hit.get();
                if w > 0. {
                    let index = trace
                        .hit((f32::from(event.position.x) - origin) / w)
                        .map(|i| i + start);
                    if d.explorer.crypto.hover != index {
                        d.explorer.crypto.hover = index;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_down(
                gpui::MouseButton::Left,
                cx.listener(move |d, event: &gpui::MouseDownEvent, _, cx| {
                    let (origin, w) = d.hit.get();
                    if w > 0.
                        && let Some(i) = click.hit((f32::from(event.position.x) - origin) / w)
                    {
                        d.crypto_command(SpotCommand::Candle(start + i), cx);
                    }
                }),
            )
            .on_hover(cx.listener(|d, inside: &bool, _, cx| {
                if !inside && d.explorer.crypto.hover.take().is_some() {
                    cx.notify()
                }
            }))
            .child(frame.element(self.hit.clone(), view.line, chosen));
        col()
            .flex_1()
            .min_h_0()
            .px_3()
            .child(div().flex().min_h_0().flex_1().child(graph).child(axis))
            .child(dates)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use artha_crypto::{DEMO_CSV, read_csv};

    #[test]
    fn compressed_gaps_are_not_clickable_or_backfilled() {
        let data = read_csv(DEMO_CSV.as_bytes()).unwrap();
        let s = data.iter().find(|s| s.pair == "ETH/BTC").unwrap();
        let plot = Frame::new(&s.bars);
        let gap = s.bars.iter().position(|b| b.missing_before > 0).unwrap();
        assert_eq!(plot.count, s.bars.len() + 1);
        assert_eq!(plot.slots[gap] - plot.slots[gap - 1], 2);
        let spot = (plot.slots[gap] as f32 - 0.5) / plot.count as f32;
        assert_eq!(plot.hit(spot), None);
        assert_eq!(plot.hit(spot + 1. / plot.count as f32), Some(gap));
        assert_eq!(plot.hit(1.), None);
    }

    #[test]
    fn one_atom_and_flat_scales_remain_legible_at_extreme_prices() {
        let mut b = read_csv(DEMO_CSV.as_bytes()).unwrap()[0].bars[0].clone();
        b.high = atoms(u128::MAX).parse().unwrap();
        b.low = atoms(u128::MAX - 1).parse().unwrap();
        b.open = b.low;
        b.close = b.high;
        let frame = Frame::new(std::slice::from_ref(&b));
        assert_eq!(frame.price(b.low), 1.);
        assert_eq!(frame.price(b.high), 0.);
        assert_eq!(frame.ticks()[0], b.high.to_string());
        assert_eq!(frame.ticks()[4], b.low.to_string());
        b.low = b.high;
        b.open = b.high;
        let flat = Frame::new(std::slice::from_ref(&b));
        assert_eq!(flat.price(b.high), 0.5);
        assert_eq!(flat.ticks()[2], b.high.to_string());
        assert_eq!(flat.ticks().iter().filter(|t| !t.is_empty()).count(), 1);
        assert_eq!(atoms(1), "0.00000001");
    }
}
