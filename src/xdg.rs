//! Queries to the system's xdg-open settings (via `xdg-mime`).

use std::path::Path;
use std::process::{Command, Stdio};

fn query(args: &[&str]) -> Option<String> {
    let out = Command::new("xdg-mime")
        .args(args)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The mime type of a file, e.g. `image/png`. Directories are `inode/directory`.
pub fn mime_type(path: &Path) -> Option<String> {
    if path.is_dir() {
        return Some("inode/directory".into());
    }
    let p = path.to_string_lossy();
    if let Some(m) = query(&["query", "filetype", &p]) {
        return Some(m.split(';').next().unwrap_or(&m).trim().to_string());
    }
    let out = Command::new("file")
        .args(["--brief", "--mime-type", "--dereference", "--"])
        .arg(path)
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The desktop file ID of the default app for a mime type.
pub fn default_app(mime: &str) -> Option<String> {
    let s = query(&["query", "default", mime])?;
    s.split(';')
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string)
}
