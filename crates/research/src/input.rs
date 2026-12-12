//! Bounds apply before selecting the requested instrument or date range.
//! Invalid hidden rows also fail the entire file.
use anyhow::{Context, Result, ensure};
use artha_domain::validate_date;
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 50_000;
const MAX_LINE: usize = 4096;

pub fn read(path: &Path) -> Result<String> {
    let meta = path
        .symlink_metadata()
        .context("cannot inspect research CSV")?;
    ensure!(meta.is_file(), "expected a regular research CSV");
    ensure!(meta.len() <= MAX_BYTES as u64, "research CSV exceeds 8 MiB");
    let file = File::open(path).context("cannot open research CSV")?;
    ensure!(
        file.metadata()?.is_file(),
        "expected a regular research CSV"
    );
    let mut text = String::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("expected readable UTF-8 CSV")?;
    ensure!(text.len() <= MAX_BYTES, "research CSV exceeds 8 MiB");
    Ok(text)
}

pub fn label(text: &str) -> Result<()> {
    ensure!((1..=256).contains(&text.len()), "expected 1-256 bytes");
    Ok(())
}

type Decoder<const N: usize, K, T> = fn([String; N]) -> Result<(K, String, T)>;

// Version keys are canonical ISO dates. Traverse newest to oldest for each
// identity, first discarding versions not yet known. Validate every row and
// reject same-day ambiguity instead of relying on file order.
pub fn snapshot<const N: usize, K: Ord, T>(
    text: &str,
    header: &str,
    as_of: &str,
    decode: Decoder<N, K, T>,
) -> Result<Vec<T>> {
    let mut history = BTreeMap::new();
    records(text, header, |fields| {
        let (key, known, row) = decode(fields)?;
        validate_date(&known).context("invalid publication date")?;
        ensure!(
            history.insert((key, known), row).is_none(),
            "ambiguous same-day revision"
        );
        Ok(())
    })?;
    let mut selected = Vec::new();
    let mut last = None;
    for ((key, known), row) in history.into_iter().rev() {
        if known.as_str() <= as_of && last.as_ref() != Some(&key) {
            selected.push(row);
            last = Some(key);
        }
    }
    Ok(selected)
}

// Validate the entire input before any date, symbol or page filter. Keep the
// same bounded CSV dialect for daily revisions and timestamped references.
pub fn records<const N: usize>(
    text: &str,
    header: &str,
    mut visit: impl FnMut([String; N]) -> Result<()>,
) -> Result<()> {
    ensure!(text.len() <= MAX_BYTES, "research CSV exceeds 8 MiB");
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    ensure!(lines.next() == Some(header), "expected header {header}");
    let mut count = 0;
    for line in lines {
        ensure!(count < MAX_ROWS, "research CSV exceeds 50000 records");
        count += 1;
        fields(line)
            .and_then(&mut visit)
            .with_context(|| format!("research CSV line {}", count + 1))?;
    }
    ensure!(count != 0, "no research records");
    Ok(())
}

// One record per physical line. Support CSV quoting and doubled quotation
// marks without accepting embedded newlines, bad quote placement or junk.
fn fields<const N: usize>(line: &str) -> Result<[String; N]> {
    ensure!(line.len() <= MAX_LINE, "record exceeds 4096 bytes");
    ensure!(
        !line.chars().any(char::is_control),
        "control character in record"
    );
    let mut chars = line.chars().peekable();
    let mut fields = std::array::from_fn(|_| String::new());
    for (i, field) in fields.iter_mut().enumerate() {
        if i != 0 {
            ensure!(chars.next() == Some(','), "expected {N} fields");
        }
        if chars.next_if_eq(&'"').is_some() {
            loop {
                let c = chars.next().context("unterminated quoted field")?;
                if c == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                field.push(c);
            }
        } else {
            while let Some(c) = chars.next_if(|c| *c != ',') {
                ensure!(c != '"', "unexpected quote in unquoted field");
                field.push(c);
            }
        }
        *field = field.trim().to_owned();
    }
    ensure!(chars.next().is_none(), "expected {N} fields");
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_bad_csv_and_bounded_overflow() {
        for line in [
            "x",
            "x,y,z",
            "x,\"y",
            "x,\"y\"z",
            "x,y\"",
            "x,y\u{1b}",
            "x,\ty",
        ] {
            assert!(fields::<2>(line).is_err());
        }
        assert!(fields::<2>(&format!("x,{}", "a".repeat(MAX_LINE))).is_err());
        let mut raw = String::from("id\n");
        for i in 0..=MAX_ROWS {
            raw.push_str(&format!("{i}\n"));
        }
        let error = snapshot(&raw, "id", "2025-01-01", |[id]| {
            Ok((id, "2024-02-29".to_owned(), ()))
        })
        .unwrap_err();
        assert!(error.to_string().contains("50000"));
    }
}
