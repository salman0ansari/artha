use super::Report;
use anyhow::{Result, anyhow, bail, ensure};
use std::{
    ffi::OsStr,
    fs,
    io::{ErrorKind, Write},
    path::Path,
};
use tempfile::NamedTempFile;

impl Report {
    /// Write a new local .md in an existing directory. Never truncates or
    /// replaces a file or follows a final symlink. No directories are created.
    /// Plaintext; choose a private directory, particularly for a portfolio.
    /// Errors deliberately omit filesystem paths, including nested IO causes.
    pub fn export_new(&self, destination: impl AsRef<Path>) -> Result<()> {
        let path = destination.as_ref();
        ensure!(
            path.extension() == Some(OsStr::new("md")),
            "expected a new .md file"
        );
        let rendered = self.render_markdown()?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        ensure!(
            fs::symlink_metadata(parent).is_ok_and(|m| m.is_dir()),
            "expected an existing report directory"
        );
        match fs::symlink_metadata(path) {
            Ok(_) => bail!("report destination already exists"),
            Err(e) if e.kind() == ErrorKind::NotFound => (),
            _ => bail!("cannot check report destination"),
        }

        // Temporary output stays on the same volume, mode 0600 on Unix.
        // The final no-clobber operation, not the precheck, arbitrates races.
        let mut file =
            NamedTempFile::new_in(parent).map_err(|_| anyhow!("cannot prepare report file"))?;
        file.write_all(rendered.as_bytes())
            .and_then(|()| file.as_file().sync_all())
            .map_err(|_| anyhow!("cannot write report file"))?;
        match file.persist_noclobber(path) {
            Ok(_) => Ok(()),
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                bail!("report destination already exists")
            }
            Err(_) => bail!("cannot save report file"),
        }
    }
}
