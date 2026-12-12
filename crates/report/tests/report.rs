use anyhow::Result;
use artha_report::{MAX_REPORT_BYTES, Metric, PortfolioSummary, Report, Section, Source};
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};
use tempfile::tempdir;

fn sample() -> Report {
    Report {
        title: "NSE:ALPHA · Synthetic".into(),
        as_of: "2024-02-29".into(),
        sections: vec![Section {
            title: "Session".into(),
            metrics: vec![
                Metric {
                    label: "Close".into(),
                    value: Some("INR 100.50".into()),
                },
                Metric {
                    label: "P/E".into(),
                    value: None,
                },
            ],
        }],
        sources: vec![
            Source {
                label: "Earlier example".into(),
                date: "2024-02-27".into(),
            },
            Source {
                label: "Synthetic demo".into(),
                date: "2024-02-29".into(),
            },
        ],
        portfolio: None,
    }
}

#[test]
fn canonical_output_is_stable_and_has_no_implicit_portfolio() -> Result<()> {
    let mut report = sample();
    let text = report.render_markdown()?;
    assert_eq!(
        text,
        r#"# NSE:ALPHA · Synthetic

**As of:** 2024-02-29 · Artha historical research

## Session

- **Close:** `INR 100.50`
- **P/E:** *Unavailable*

## Sources

- 2024-02-29 · `Synthetic demo`
- 2024-02-27 · `Earlier example`

Historical observations only. Not live quotes or recommendations.
"#
    );
    report.sources.reverse();
    report.sources.push(report.sources[0].clone());
    assert_eq!(report.render_markdown()?, text);
    Ok(())
}

#[test]
fn private_summary_is_explicit_exact_and_dated() -> Result<()> {
    let mut report = sample();
    report.portfolio = Some(PortfolioSummary {
        date: "2024-02-28".into(),
        cash_paise: 9_007_199_254_740_993,
        realized_paise: -1,
        equity_paise: None,
        unrealized_paise: None,
    });
    let text = report.render_markdown()?;
    assert!(text.contains("## Private portfolio"));
    assert!(text.contains("**Snapshot date:** `2024-02-28`"));
    assert!(text.contains("**Cash:** `INR 90071992547409.93`"));
    assert!(text.contains("**Realized P&L:** `INR -0.01`"));
    assert!(text.contains("**Equity:** *Unavailable*"));
    report.portfolio.as_mut().unwrap().date = "2024-03-01".into();
    assert!(report.render_markdown().is_err());
    let summary = report.portfolio.as_mut().unwrap();
    summary.date = "2024-02-29".into();
    summary.equity_paise = Some(summary.cash_paise + 1);
    assert!(report.render_markdown().is_err());
    report.portfolio.as_mut().unwrap().unrealized_paise = Some(0);
    assert!(
        report
            .render_markdown()?
            .contains("**Equity:** `INR 90071992547409.94`")
    );
    Ok(())
}

#[test]
fn rejects_invalid_dates_unattributed_snapshots_and_ambiguous_rows() {
    let mut bad = sample();
    bad.as_of = "2023-02-29".into();
    assert!(bad.render_markdown().is_err());
    let mut bad = sample();
    bad.sources[0].date = "2024-03-01".into();
    assert!(bad.render_markdown().is_err());
    bad.sources.clear();
    assert!(bad.render_markdown().is_err());
    let mut bad = sample();
    bad.sections[0].title = "Sources".into();
    assert!(bad.render_markdown().is_err());
    let mut bad = sample();
    bad.sections[0].metrics[1].label = "close".into();
    assert!(bad.render_markdown().is_err());
    for invalid in ["", " ", "NaN", "+inf", "-Infinity", "null"] {
        let mut bad = sample();
        bad.sections[0].metrics[0].value = Some(invalid.into());
        assert!(bad.render_markdown().is_err());
    }
}

#[test]
fn unsafe_text_is_not_rendered_or_echoed_from_any_slot() {
    for danger in [
        "<script>alert(1)</script>",
        "![image](https://example.invalid)",
        "heading\n# Surprise",
        "\r---",
        "\tlink",
        "value`code`",
        "**bold**",
        "JS\u{202e}spoof",
        "row\u{2028}separator",
        "javascript:alert(1)",
        "file:///private/secret",
        "https://example.invalid",
        "/private/notes",
        "C:\\private\\notes",
        "Bearer inventedsecret",
        "api_key:NOTREAL",
    ] {
        for slot in 0..5 {
            let mut bad = sample();
            match slot {
                0 => bad.title = danger.into(),
                1 => bad.sections[0].title = danger.into(),
                2 => bad.sections[0].metrics[0].label = danger.into(),
                3 => bad.sections[0].metrics[0].value = Some(danger.into()),
                _ => bad.sources[0].label = danger.into(),
            }
            let err = bad.render_markdown().unwrap_err();
            assert!(!format!("{err:#}").contains(danger));
        }
    }
}

#[test]
fn local_labels_unicode_and_source_provenance_survive() -> Result<()> {
    let mut r = sample();
    r.title = "NSE:A_B · भाव".into();
    r.sections[0].metrics[0].value = Some("₹ 53.70 (-2.30%)".into());
    let tag = format!(
        "upstox-local:NSE_EQ|IN0000000000:days/1:2024-02-01:2024-02-27:sha256:{}",
        "a".repeat(64)
    );
    r.sources[0].label = tag.clone();
    let text = r.render_markdown()?;
    assert!(text.contains("NSE:A\\_B · भाव"));
    assert!(text.contains("₹ 53.70 (-2.30%)"));
    assert!(text.contains(&tag));
    Ok(())
}

#[test]
fn bounded_content_and_record_counts() -> Result<()> {
    let mut report = sample();
    report.title = "a".repeat(161);
    assert!(report.render_markdown().is_err());
    let mut report = sample();
    report.sources = vec![report.sources[0].clone(); 33];
    assert!(report.render_markdown().is_err());
    let mut report = sample();
    report.sections = (0..5)
        .map(|s| Section {
            title: format!("Desk {s}"),
            metrics: (0..32)
                .map(|n| Metric {
                    label: format!("Metric {n}"),
                    value: Some("x ".repeat(79) + "ok"),
                })
                .collect(),
        })
        .collect();
    assert!(report.render_markdown()?.len() <= MAX_REPORT_BYTES);
    report.sections.push(sample().sections.remove(0));
    assert!(report.render_markdown().is_err());
    Ok(())
}

#[test]
fn export_only_creates_new_md_and_never_leaks_paths_in_errors() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("private-display-name.md");
    let report = sample();
    let mut bad = report.clone();
    bad.title = "<bad>".into();
    assert!(bad.export_new(&path).is_err());
    assert!(!path.exists());
    report.export_new(&path)?;
    let original = fs::read_to_string(&path)?;
    assert_eq!(original, report.render_markdown()?);
    let mut other = report.clone();
    other.title = "Other report".into();
    for refused in [
        path.clone(),
        tmp.path().join("private-display-name.html"),
        tmp.path().join("private-display-name/missing.md"),
    ] {
        let e = other.export_new(refused).unwrap_err();
        assert!(!format!("{e:#}").contains("private-display-name"));
    }
    assert_eq!(fs::read_to_string(&path)?, original);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}

#[cfg(unix)]
#[test]
fn private_new_file_and_rejection_of_dangling_or_existing_symlinks() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let tmp = tempdir()?;
    let output = tmp.path().join("new.md");
    sample().export_new(&output)?;
    assert_eq!(fs::metadata(&output)?.permissions().mode() & 0o777, 0o600);
    for target in ["new.md", "absent.md"] {
        let link = tmp.path().join(format!("link-{target}"));
        symlink(tmp.path().join(target), &link)?;
        assert!(sample().export_new(&link).is_err());
        assert!(link.is_symlink());
    }
    assert!(!tmp.path().join("absent.md").exists());
    Ok(())
}

#[test]
fn concurrent_exports_publish_exactly_one_complete_report() -> Result<()> {
    let tmp = tempdir()?;
    let path = tmp.path().join("new.md");
    let start = Arc::new(Barrier::new(2));
    let mut threads = Vec::new();
    for title in ["First snapshot", "Second snapshot"] {
        let mut r = sample();
        r.title = title.into();
        let path = path.clone();
        let start = start.clone();
        threads.push(thread::spawn(move || {
            start.wait();
            r.export_new(&path)
                .ok()
                .map(|()| r.render_markdown().unwrap())
        }));
    }
    let successes: Vec<_> = threads
        .into_iter()
        .filter_map(|t| t.join().unwrap())
        .collect();
    assert_eq!(successes.len(), 1);
    assert_eq!(fs::read_to_string(path)?, successes[0]);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}
