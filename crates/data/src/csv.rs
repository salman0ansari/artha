//! Narrow, bounded CSV dialect: UTF-8, one record per physical line.
use anyhow::{Context, Result, ensure};
use artha_domain::{Bar, normalize_instrument, parse_inr};
use std::io::{BufRead, BufReader, Read};

pub const CSV_HEADER: &str = "instrument,date,open,high,low,close,volume,source";
const MAX_LINE: u64 = 16 * 1024;
const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ROWS: usize = 1_000_000;

fn line(input: &mut impl BufRead, remaining: &mut u64) -> Result<Option<String>> {
    let mut bytes = Vec::new();
    let count = input.take(MAX_LINE + 1).read_until(b'\n', &mut bytes)?;
    if count == 0 {
        return Ok(None);
    }
    ensure!(count as u64 <= MAX_LINE, "CSV record exceeds 16 KiB");
    ensure!(count as u64 <= *remaining, "CSV exceeds total byte limit");
    *remaining -= count as u64;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    let row = String::from_utf8(bytes).context("expected UTF-8 CSV")?;
    ensure!(
        !row.chars().any(char::is_control),
        "control characters in CSV"
    );
    Ok(Some(row))
}

pub fn records(reader: impl Read) -> Result<impl Iterator<Item = Result<(Bar, String)>>> {
    bounded_records(reader, MAX_BYTES, MAX_ROWS)
}

fn bounded_records(
    reader: impl Read,
    mut remaining: u64,
    max_rows: usize,
) -> Result<impl Iterator<Item = Result<(Bar, String)>>> {
    // A single extra byte distinguishes an exact fit from a truncated file.
    // Never turn a size limit into a successful import of a valid prefix.
    let mut input = BufReader::new(reader.take(remaining + 1));
    let header = line(&mut input, &mut remaining)?.context("missing CSV header")?;
    ensure!(
        header.strip_prefix('\u{feff}').unwrap_or(&header) == CSV_HEADER,
        "expected header {CSV_HEADER}"
    );
    let mut rows = 0;
    Ok(std::iter::from_fn(move || {
        line(&mut input, &mut remaining).transpose().map(|line| {
            let line = line?;
            ensure!(rows < max_rows, "CSV data row limit exceeded ({max_rows})");
            rows += 1;
            parse(&line)
        })
    }))
}

fn parse(row: &str) -> Result<(Bar, String)> {
    let mut chars = row.chars().peekable();
    let mut fields: [String; 8] = Default::default();
    for (i, field) in fields.iter_mut().enumerate() {
        if i != 0 {
            ensure!(chars.next() == Some(','), "expected exactly eight fields");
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
                ensure!(c != '"', "quote in unquoted field");
                field.push(c);
            }
        }
    }
    ensure!(chars.next().is_none(), "unexpected data after final field");
    let [key, date, open, high, low, close, volume, source] = fields;
    let volume = volume.trim();
    ensure!(
        !volume.is_empty() && volume.bytes().all(|b| b.is_ascii_digit()),
        "volume must be an unsigned integer"
    );
    let bar = Bar {
        instrument: normalize_instrument(&key)?,
        date: date.trim().to_owned(),
        open_paise: parse_inr(&open)?,
        high_paise: parse_inr(&high)?,
        low_paise: parse_inr(&low)?,
        close_paise: parse_inr(&close)?,
        volume: volume.parse().context("volume exceeds integer range")?,
    };
    Ok((bar, source))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Database;

    const ROW: &str = "NSE:TEST,2025-01-01,1,2,1,2,12,fixture";

    #[test]
    fn reject_a_valid_prefix_if_byte_or_row_limit_is_exceeded() -> Result<()> {
        let db = Database::memory()?;
        let prefix = format!("{CSV_HEADER}\n{ROW}\n");
        let bytes = prefix.len() as u64;
        let over = format!("{prefix}{ROW}\n");
        let mut reader = over.as_bytes();
        let err = db
            .import(bounded_records(&mut reader, bytes, 2)?, false)
            .unwrap_err();
        assert!(format!("{err:#}").contains("byte limit"));
        assert_eq!(reader, &over.as_bytes()[prefix.len() + 1..]);
        assert!(db.instruments()?.is_empty());

        let rows = bounded_records(over.as_bytes(), over.len() as u64, 1)?;
        let err = db.import(rows, false).unwrap_err();
        assert!(format!("{err:#}").contains("row limit exceeded (1)"));
        assert!(db.instruments()?.is_empty());
        assert!(bounded_records(prefix.as_bytes(), 1, 1).is_err());

        let exact = bounded_records(prefix.as_bytes(), bytes, 1)?;
        assert_eq!(db.import(exact, false)?.inserted, 1);
        Ok(())
    }

    #[test]
    fn physical_line_limit_counts_terminators_and_allows_no_final_newline() -> Result<()> {
        let line = format!("{ROW:>width$}", width = MAX_LINE as usize);
        let db = Database::memory()?;
        let input = format!("{CSV_HEADER}\r\n{line}\n");
        let err = db.import_csv(input.as_bytes()).unwrap_err();
        assert!(format!("{err:#}").contains("16 KiB"));
        assert!(db.instruments()?.is_empty());
        let no_lf = input.strip_suffix('\n').unwrap();
        assert_eq!(db.import_csv(no_lf.as_bytes())?.inserted, 1);
        Ok(())
    }
}
