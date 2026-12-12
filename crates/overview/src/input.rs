//! One bounded UTF-8 record per physical line. A matching header determines
//! the delimiter. Never infer types, skip bad rows or accept a valid prefix.
use anyhow::{Context, Result, ensure};
use std::{fs::File, io::Read, path::Path};

const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 50_000;
const MAX_LINE: usize = 4096;

pub fn label(text: &str, limit: usize) -> Result<()> {
    ensure!(
        (1..=limit).contains(&text.len()),
        "expected 1-{limit} bytes"
    );
    Ok(())
}

pub fn read<const N: usize>(
    path: &Path,
    header: [&str; N],
    mut visit: impl FnMut([String; N]) -> Result<()>,
) -> Result<()> {
    let meta = path
        .symlink_metadata()
        .context("cannot inspect observation file")?;
    ensure!(meta.is_file(), "expected a regular local file");
    ensure!(meta.len() <= MAX_BYTES as u64, "input exceeds 8 MiB");
    let file = File::open(path).context("cannot open observation file")?;
    ensure!(file.metadata()?.is_file(), "expected a regular local file");
    let mut text = String::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_string(&mut text)
        .context("expected readable UTF-8")?;
    ensure!(text.len() <= MAX_BYTES, "input exceeds 8 MiB");
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(&text).lines();
    let first = lines.next().context("missing input header")?;
    let sep = if first == header.join("\t") {
        '\t'
    } else {
        ensure!(
            first == header.join(","),
            "expected header {}",
            header.join(",")
        );
        ','
    };
    let mut count = 0;
    for line in lines {
        count += 1;
        ensure!(count <= MAX_ROWS, "input exceeds 50000 records");
        fields(line, sep)
            .and_then(&mut visit)
            .with_context(|| format!("input line {}", count + 1))?;
    }
    ensure!(count > 0, "no data records");
    Ok(())
}

fn fields<const N: usize>(line: &str, sep: char) -> Result<[String; N]> {
    ensure!(line.len() <= MAX_LINE, "line exceeds 4096 bytes");
    let mut chars = line.chars().peekable();
    let mut fields = std::array::from_fn(|_| String::new());
    for (index, field) in fields.iter_mut().enumerate() {
        if index > 0 {
            ensure!(chars.next() == Some(sep), "expected {N} fields");
        }
        if chars.next_if_eq(&'"').is_some() {
            loop {
                let c = chars.next().context("unclosed quote")?;
                if c == '"' && chars.next_if_eq(&'"').is_none() {
                    break;
                }
                field.push(c);
            }
        } else {
            while let Some(c) = chars.next_if(|c| *c != sep) {
                ensure!(c != '"', "quote in unquoted field");
                field.push(c);
            }
        }
        ensure!(
            !field.chars().any(char::is_control),
            "control character in field"
        );
        *field = field.trim().to_owned();
    }
    ensure!(chars.next().is_none(), "unexpected trailing data");
    Ok(fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_controls_and_bounds() {
        assert_eq!(
            fields::<2>(r#"a,"b, ""c""""#, ',').unwrap(),
            ["a", "b, \"c\""]
        );
        for bad in [
            "", "a,b,c", "a,b,", "a,b\"", "a,\"b", "a,\"b\"x", "a,\t", "a,\0",
        ] {
            assert!(fields::<2>(bad, ',').is_err());
        }
        assert!(fields::<2>("a\t\"\t\"", '\t').is_err());
        assert!(fields::<2>(&format!("a,{}", "b".repeat(MAX_LINE)), ',').is_err());
    }

    #[test]
    fn reject_over_limit_files_and_directories() -> Result<()> {
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new()?;
        writeln!(file, "id")?;
        file.write_all("x\n".repeat(MAX_ROWS + 1).as_bytes())?;
        let check = |path: &Path| read(path, ["id"], |_| Ok(()));
        assert!(
            check(file.path())
                .unwrap_err()
                .to_string()
                .contains("50000")
        );
        file.as_file().set_len((MAX_BYTES + 1) as u64)?;
        assert!(
            check(file.path())
                .unwrap_err()
                .to_string()
                .contains("8 MiB")
        );
        assert!(check(file.path().parent().unwrap()).is_err());
        Ok(())
    }
}
