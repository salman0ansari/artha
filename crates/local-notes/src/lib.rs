//! Explicit, blocking, extractive notes. This crate receives one chosen report,
//! not a file name, workspace, credential, chat history or instruction file.
//! Only original report fields are displayed. Model text is never executed,
//! printed, or passed to a second model.
//!
//! Use a trusted Ollama server with cloud disabled. A loopback address and
//! a successful status check cannot authenticate a process or police its logs.
#![forbid(unsafe_code)]

mod ollama;
mod snapshot;

pub use artha_report::MAX_REPORT_BYTES;
use serde::Serialize;
use sha2::{Digest, Sha256};

pub const DEFAULT_PORT: u16 = 11434;
const MAX_HIGHLIGHTS: usize = 5;

/// Diagnostics deliberately exclude the input, model output and HTTP body.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum Error {
    #[error("expected a local Ollama model name with an optional namespace and tag")]
    Model,
    #[error("expected a loopback port from 1 to 65535")]
    Port,
    #[error("expected an unmodified Artha Markdown research report")]
    Report,
    #[error("export the report without the private portfolio before requesting local notes")]
    Private,
    #[error("local notes size limit exceeded")]
    TooLarge,
    #[error("local Ollama request failed or timed out")]
    Transport,
    #[error("no report sent: a trusted Ollama with /api/status and OLLAMA_NO_CLOUD=1 is required")]
    CloudStatus,
    #[error("local Ollama generation returned HTTP {0}")]
    Status(u16),
    #[error("expected a completed local selection of distinct report rows")]
    Response,
}

#[derive(Serialize)]
struct Row<'a> {
    id: usize,
    section: &'a str,
    metric: &'a str,
    value: Option<&'a str>,
}

/// Select up to five highlights from an existing public Artha Markdown export.
/// The caller must bound the read to [MAX_REPORT_BYTES] and explicitly choose
/// both the model and the report. No automatic discovery, pull or fallback.
/// Call from a blocking worker, not on a UI thread or inside an async runtime.
pub fn summarize(model: &str, report_markdown: &str, port: Option<u16>) -> Result<String, Error> {
    let port = port.unwrap_or(DEFAULT_PORT);
    if port == 0 {
        return Err(Error::Port);
    }
    if !ollama::valid_model(model) {
        return Err(Error::Model);
    }
    let report = snapshot::read(report_markdown)?;
    let mut rows = Vec::new();
    for section in &report.sections {
        for metric in &section.metrics {
            rows.push(Row {
                id: rows.len() + 1,
                section: &section.title,
                metric: &metric.label,
                value: metric.value.as_deref(),
            });
        }
    }
    // The title, source labels, report hash and path are not part of the request.
    let highlights = ollama::select(port, model, &report.as_of, &rows)?;
    let hash = Sha256::digest(report_markdown.as_bytes());
    let mut text = format!(
        "Artha highlights: {} (as of {})\nSelected by Ollama: {} · {} of {} rows\n",
        report.title,
        report.as_of,
        model,
        highlights.len(),
        rows.len(),
    );
    for row in highlights {
        text.push_str(&format!(
            "\n- {} / {}: {}",
            row.section,
            row.metric,
            row.value.unwrap_or("Unavailable")
        ));
    }
    text.push_str(&format!(
        "\n\nReport SHA-256: {hash:x}\nHistorical only. Selection may omit context. Verify figures and dates against the original report and sources. Not investment advice."
    ));
    Ok(text)
}
