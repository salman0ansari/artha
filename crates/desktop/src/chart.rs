//! Native GPUI paths; the horizontal axis counts observed sessions, not days.
//! Plot at most 251 bars; SMA warmup still uses the full prior series.
use super::store::Snapshot;
use super::ui::{COPPER, DOWN, GRID, UP};
use artha_analytics::Indicators;
use artha_domain::Bar;
use gpui::{Bounds, PathBuilder, Window, canvas, fill, point, prelude::*, px, rgb, rgba, size};
use std::{cell::Cell, rc::Rc, sync::Arc};

pub use artha_views::RANGES;
pub type Hit = Rc<Cell<(f32, f32)>>;

#[derive(Clone)]
pub struct Plot {
    bars: Arc<[Bar]>,
    studies: Arc<[Indicators]>,
    pub start: usize,
    end: usize,
    pub low: i64,
    pub high: i64,
    pub change: Option<f64>,
    axis: (f64, f64),
    peak: u64,
}

impl Plot {
    pub fn new(data: &Snapshot, range: usize) -> Option<Self> {
        Self::through(data, data.bars.len(), RANGES[range])
    }

    // Reuse the same bounded worker-side preview for Market and Screens.
    // 21 plotted closes plus 19 earlier closes seed the first SMA 20.
    pub fn recent(history: &[Bar]) -> anyhow::Result<Option<Self>> {
        let history = &history[history.len().saturating_sub(40)..];
        let data = Snapshot {
            indicators: artha_analytics::indicators(history)?.into(),
            bars: history.to_vec().into(),
            ..Default::default()
        };
        Ok(Self::through(&data, history.len(), 20))
    }

    // End is exclusive. Clip prices, volume and the SMA range to the same
    // historical endpoint; retain all earlier warmup observations.
    pub fn through(data: &Snapshot, end: usize, sessions: usize) -> Option<Self> {
        let start = end.saturating_sub(sessions.saturating_add(1));
        let series = data.bars.get(start..end)?;
        let first = series.first()?;
        let last = series.last()?;
        let low = series.iter().map(|b| b.low_paise).min()?;
        let high = series.iter().map(|b| b.high_paise).max()?;
        let peak = series.iter().map(|b| b.volume).max()?.max(1);
        let (mut min, mut max) = (low as f64, high as f64);
        for avg in data
            .indicators
            .get(start..end)?
            .iter()
            .filter_map(|i| i.sma_20_paise)
        {
            min = min.min(avg);
            max = max.max(avg);
        }
        let pad = ((max - min) * 0.08).max(2.0);
        let axis = ((min - pad).max(0.), max + pad);
        let change = (series.len() > 1).then(|| {
            (last.close_paise - first.close_paise) as f64 * 100. / first.close_paise as f64
        });
        Some(Self {
            bars: data.bars.clone(),
            studies: data.indicators.clone(),
            start,
            end,
            low,
            high,
            change,
            axis,
            peak,
        })
    }
    pub fn bars(&self) -> &[Bar] {
        &self.bars[self.start..self.end]
    }
    pub fn ticks(&self) -> [i64; 5] {
        std::array::from_fn(|n| {
            (self.axis.1 - (self.axis.1 - self.axis.0) * n as f64 / 4.).round() as i64
        })
    }
    pub fn element(self, hit: Hit, candles: bool, cursor: Option<usize>) -> impl IntoElement {
        canvas(
            move |bounds, _, _| hit.set((bounds.origin.x.into(), bounds.size.width.into())),
            move |bounds, _, window, _| {
                let w = f32::from(bounds.size.width);
                let h = f32::from(bounds.size.height);
                if w < 2. || h < 2. {
                    return;
                }
                let top = 8.;
                let bottom = (h * 0.8 - 8.).max(9.);
                let series = self.bars();
                let step = w / series.len() as f32;
                let x = |i: usize| (i as f32 + 0.5) * step;
                let y = |v: f64| {
                    top + (bottom - top) * ((self.axis.1 - v) / (self.axis.1 - self.axis.0)) as f32
                };
                let pt = |x: f32, y: f32| bounds.origin + point(px(x), px(y));
                let rect =
                    |win: &mut Window, x: f32, y: f32, width: f32, height: f32, color: u32| {
                        win.paint_quad(fill(
                            Bounds::new(pt(x, y), size(px(width), px(height))),
                            rgb(color),
                        ));
                    };
                for i in 0..5 {
                    rect(
                        window,
                        0.,
                        top + (bottom - top) * i as f32 / 4.,
                        w,
                        1.,
                        GRID,
                    );
                }
                for i in 0..=6 {
                    rect(window, (w - 1.) * i as f32 / 6., top, 1., h - top, GRID);
                }
                let mut line = PathBuilder::stroke(px(2.));
                let mut area = PathBuilder::fill();
                let mut avg = PathBuilder::stroke(px(1.5));
                let mut averages = 0;
                area.move_to(pt(x(0), bottom));
                for (i, bar) in series.iter().enumerate() {
                    let center = x(i);
                    let cy = y(bar.close_paise as f64);
                    let positive = bar.close_paise >= bar.open_paise;
                    let color = if positive { UP } else { DOWN };
                    let width = (step * 0.65).clamp(1., 25.);
                    let vol = h * 0.16 * (bar.volume as f64 / self.peak as f64) as f32;
                    rect(
                        window,
                        center - width / 2.,
                        h - vol,
                        width,
                        vol,
                        if positive { 0x33594f } else { 0x693e3c },
                    );
                    if candles {
                        let oy = y(bar.open_paise as f64);
                        let hi = y(bar.high_paise as f64);
                        let lo = y(bar.low_paise as f64);
                        rect(window, center - 0.5, hi, 1., (lo - hi).max(1.), color);
                        rect(
                            window,
                            center - width / 2.,
                            oy.min(cy),
                            width,
                            (oy - cy).abs().max(1.5),
                            color,
                        );
                    } else {
                        if i == 0 {
                            line.move_to(pt(center, cy));
                        } else {
                            line.line_to(pt(center, cy));
                        }
                        area.line_to(pt(center, cy));
                    }
                    if let Some(value) = self.studies[self.start + i].sma_20_paise {
                        if averages == 0 {
                            avg.move_to(pt(center, y(value)));
                        } else {
                            avg.line_to(pt(center, y(value)));
                        }
                        averages += 1;
                    }
                }
                if !candles && series.len() > 1 {
                    area.line_to(pt(x(series.len() - 1), bottom));
                    area.close();
                    if let Ok(path) = area.build() {
                        window.paint_path(path, rgba(0xeea06215));
                    }
                    if let Ok(path) = line.build() {
                        window.paint_path(path, rgb(COPPER));
                    }
                }
                if averages > 1
                    && let Ok(path) = avg.build()
                {
                    window.paint_path(path, rgb(0x92a9cb));
                }
                let i = cursor.unwrap_or(series.len() - 1).min(series.len() - 1);
                let close = y(series[i].close_paise as f64);
                if cursor.is_some() {
                    rect(window, x(i), top, 1., h - top, 0x81776b);
                    rect(window, 0., close, w, 1., 0x81776b);
                }
                if !candles || cursor.is_some() {
                    rect(window, x(i) - 3., close - 3., 6., 6., COPPER);
                }
            },
        )
        .size_full()
    }
}

pub fn sparkline(points: Vec<i64>, color: u32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            if points.len() < 2 {
                return;
            }
            let min = *points.iter().min().unwrap();
            let span = (*points.iter().max().unwrap() - min).max(1) as f32;
            let mut path = PathBuilder::stroke(px(1.5));
            for (i, v) in points.iter().enumerate() {
                let p = bounds.origin
                    + point(
                        bounds.size.width * (i as f32 / (points.len() - 1) as f32),
                        bounds.size.height * (1. - (*v - min) as f32 / span),
                    );
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, rgb(color));
            }
        },
    )
    .w(px(54.))
    .h(px(20.))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_range_uses_endpoint_closes_and_prior_warmup() {
        let db = artha_data::Database::memory().unwrap();
        db.load_demo().unwrap();
        let bars = db.bars("NSE:ALPHA").unwrap();
        let mut snap = Snapshot {
            indicators: artha_analytics::indicators(&bars).unwrap().into(),
            bars: bars.into(),
            ..Default::default()
        };
        let plot = Plot::new(&snap, 0).unwrap();
        assert_eq!(plot.bars().len(), 6);
        assert!(plot.studies[plot.start].sma_20_paise.is_some());
        assert!(
            (plot.change.unwrap() - plot.studies.last().unwrap().return_5_pct.unwrap()).abs()
                < 1e-8
        );
        let historical = Plot::through(&snap, 16, 5).unwrap();
        assert_eq!(historical.bars(), &snap.bars[10..16]);
        assert_eq!(
            historical.peak,
            snap.bars[10..16].iter().map(|b| b.volume).max().unwrap()
        );
        assert!(Plot::through(&snap, 0, 5).is_none());
        assert!(Plot::through(&snap, snap.bars.len() + 1, 5).is_none());
        snap.bars = vec![snap.bars[0].clone()].into();
        assert!(Plot::new(&snap, 0).unwrap().change.is_none());
        assert!(Plot::new(&Snapshot::default(), 0).is_none());
    }
}
