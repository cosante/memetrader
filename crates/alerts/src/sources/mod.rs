//! Built-in [`crate::AlertSource`]s. Every one is read-only, and treats
//! a missing file or directory as "no alerts yet", never an error.

pub mod audits;
pub mod inbox;
pub mod kill;
pub mod notices;
pub mod shadow;

use std::path::Path;

use crate::AlertsError;

pub(crate) fn io_err(path: &Path, e: std::io::Error) -> AlertsError {
    AlertsError::Io {
        path: path.display().to_string(),
        message: e.to_string(),
    }
}

/// Files directly inside `dir` whose name ends with `suffix`, sorted.
/// A missing directory yields an empty list.
pub(crate) fn files_with_suffix(
    dir: &Path,
    suffix: &str,
) -> crate::AlertsResult<Vec<std::path::PathBuf>> {
    let rd = match std::fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(io_err(dir, e)),
    };
    let mut out = Vec::new();
    for entry in rd {
        let entry = entry.map_err(|e| io_err(dir, e))?;
        let path = entry.path();
        let is_match = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(suffix) && !n.starts_with('.'));
        if is_match && path.is_file() {
            out.push(path);
        }
    }
    out.sort();
    Ok(out)
}

/// Cut `s` to at most `max` chars, on a char boundary, adding `…`.
pub(crate) fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}
