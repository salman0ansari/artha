//! cargo run -p artha-report --example synthetic_report
//! An invented instrument and prices. Prints only; no files are read or saved.
use anyhow::Result;
use artha_report::{Metric, Report, Section, Source};

fn main() -> Result<()> {
    let report = Report {
        title: "NSE:ALPHA · Synthetic example".into(),
        as_of: "2025-01-02".into(),
        sections: vec![Section {
            title: "Daily session".into(),
            metrics: vec![
                Metric {
                    label: "Close".into(),
                    value: Some("INR 104.32".into()),
                },
                Metric {
                    label: "Volume".into(),
                    value: Some("25,000 shares".into()),
                },
                Metric {
                    label: "RSI (14)".into(),
                    value: None,
                },
            ],
        }],
        sources: vec![Source {
            date: "2025-01-02".into(),
            label: "Synthetic demo".into(),
        }],
        portfolio: None,
    };
    print!("{}", report.render_markdown()?);
    Ok(())
}
