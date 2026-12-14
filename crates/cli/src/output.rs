//! Atomic output files: write to a hidden temp file in the destination
//! directory, then publish with a no-clobber hard link (or atomic rename with
//! --force). The temp file is removed on every failure path via `Drop`.

use std::{
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use crate::CliError;

/// Fail early if `path` exists (without `force`) or is a directory.
pub fn check_writable(path: &Path, force: bool) -> Result<(), CliError> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => Err(CliError::Output(format!(
            "output {} is a directory",
            path.display()
        ))),
        Ok(_) if !force => Err(CliError::Output(format!(
            "output {} already exists; pass --force to replace it",
            path.display()
        ))),
        _ => Ok(()),
    }
}

pub struct TempOutput {
    temp: PathBuf,
    target: PathBuf,
    committed: bool,
}

impl TempOutput {
    pub fn new(target: &Path) -> Result<Self, CliError> {
        let name = target
            .file_name()
            .ok_or_else(|| CliError::Output(format!("invalid output path {}", target.display())))?;
        let dir = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        if !dir.is_dir() {
            return Err(CliError::Output(format!(
                "output directory {} does not exist",
                dir.display()
            )));
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0);
        let temp = dir.join(format!(
            ".{}.fluxframe-{}-{nanos}.partial",
            name.to_string_lossy(),
            std::process::id()
        ));
        Ok(Self {
            temp,
            target: target.to_owned(),
            committed: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.temp
    }

    /// Publish the temp file at the target path.
    pub fn commit(mut self, force: bool) -> Result<(), CliError> {
        let publish = if force {
            std::fs::rename(&self.temp, &self.target)
        } else {
            // hard_link fails atomically if the target already exists.
            std::fs::hard_link(&self.temp, &self.target)
                .and_then(|()| std::fs::remove_file(&self.temp))
        };
        publish.map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => CliError::Output(format!(
                "output {} already exists; pass --force to replace it",
                self.target.display()
            )),
            _ => CliError::Output(format!("cannot publish {}: {e}", self.target.display())),
        })?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for TempOutput {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.temp);
        }
    }
}
