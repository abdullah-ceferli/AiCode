//! Per-run, opt-in access to UTF-8 data files in one trusted directory.
use crate::engine::{Budget, runtime};
use crate::{MAX_BYTES, Result};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const MAX_OPS: usize = 256;
static TEMP_ID: AtomicU64 = AtomicU64::new(0);

fn file_error(pc: usize, err: std::io::Error) -> crate::Error {
    runtime(pc, "file_io", err.to_string())
}

fn valid(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    !stem.is_empty()
        && name.len() <= 128
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
        && !matches!(stem.as_str(), "CON" | "AUX" | "NUL" | "PRN")
        && !(stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn regular(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    meta.is_file() && !meta.file_type().is_symlink()
}

impl Budget {
    pub fn data_path(&mut self, pc: usize, name: &str) -> Result<(PathBuf, bool)> {
        let root = self.access.files.as_ref().ok_or_else(|| {
            runtime(
                pc,
                "files_disabled",
                "Choose --fs-read DIR for reads or --fs DIR for writes.",
            )
        })?;
        if self.file_ops >= MAX_OPS {
            return Err(runtime(
                pc,
                "file_limit",
                "At most 256 file operations per run.",
            ));
        }
        self.file_ops += 1;
        if !valid(name) {
            return Err(runtime(
                pc,
                "file_name",
                "Use a simple ASCII file name without directories.",
            ));
        }
        if !root.is_dir() {
            return Err(runtime(pc, "file_root", "Expected an existing directory."));
        }
        let path = root.join(name);
        let present = match fs::symlink_metadata(&path) {
            Ok(meta) if regular(&meta) => true,
            Ok(_) => {
                return Err(runtime(
                    pc,
                    "file_type",
                    "Only regular data files are allowed.",
                ));
            }
            Err(e) if e.kind() == ErrorKind::NotFound => false,
            Err(e) => return Err(file_error(pc, e)),
        };
        Ok((path, present))
    }

    pub fn read_data(&mut self, pc: usize, path: &Path) -> Result<String> {
        let file = File::open(path).map_err(|e| file_error(pc, e))?;
        let mut bytes = Vec::new();
        file.take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| file_error(pc, e))?;
        if bytes.len() > MAX_BYTES {
            return Err(runtime(pc, "size_limit", "File exceeds 1 MiB."));
        }
        self.text(pc, bytes.len())?;
        String::from_utf8(bytes).map_err(|_| runtime(pc, "encoding", "Expected a UTF-8 file."))
    }

    pub fn allow_file_write(&self, pc: usize) -> Result<()> {
        if self.access.files_read_only {
            return Err(runtime(
                pc,
                "files_read_only",
                "This directory only allows read, load and exists.",
            ));
        }
        Ok(())
    }

    pub fn write_data(&mut self, pc: usize, path: &Path, content: &str) -> Result<()> {
        self.allow_file_write(pc)?;
        if content.len() > MAX_BYTES {
            return Err(runtime(pc, "size_limit", "File exceeds 1 MiB."));
        }
        self.text(pc, content.len())?;
        // Stage next to the destination. A failed write leaves existing data intact.
        let (temp, mut file) = loop {
            let id = TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let temp = path.with_file_name(format!(".aicode-{}-{id}.tmp", std::process::id()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(f) => break (temp, f),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && id % 32 != 31 => continue,
                Err(e) => return Err(file_error(pc, e)),
            }
        };
        let result = file
            .write_all(content.as_bytes())
            .and_then(|_| file.flush());
        drop(file);
        if let Err(e) = result.and_then(|_| fs::rename(&temp, path)) {
            let _ = fs::remove_file(&temp);
            return Err(file_error(pc, e));
        }
        Ok(())
    }
}
