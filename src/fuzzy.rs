//! What happens when a target is not found: pick with fzf, or print suggestions.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use crate::util::{self, Error, Result};

const MAX_DEPTH: usize = 4;
const MAX_ENTRIES: usize = 20_000;
const SKIP_DIRS: [&str; 4] = ["node_modules", "target", "__pycache__", ".git"];

/// Files and folders below the current directory (relative paths).
pub fn walk(show_hidden: bool) -> Vec<String> {
    fn visit(dir: &Path, prefix: &str, depth: usize, hidden: bool, out: &mut Vec<String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            if out.len() >= MAX_ENTRIES {
                return;
            }
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if (!hidden && name.starts_with('.')) || SKIP_DIRS.contains(&name.as_str()) {
                continue;
            }
            let rel = format!("{prefix}{name}");
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            out.push(if is_dir {
                format!("{rel}/")
            } else {
                rel.clone()
            });
            if is_dir && depth < MAX_DEPTH {
                visit(&e.path(), &format!("{rel}/"), depth + 1, hidden, out);
            }
        }
    }
    let mut out = Vec::new();
    visit(Path::new("."), "", 1, show_hidden, &mut out);
    out
}

/// Ranks candidates by how well their name matches the query.
pub fn suggestions(
    query: &str,
    candidates: impl IntoIterator<Item = String>,
    limit: usize,
) -> Vec<String> {
    let q = query.to_lowercase();
    let max_dist = (q.chars().count() / 3).max(1);
    let mut scored: Vec<(usize, usize, String)> = candidates
        .into_iter()
        .filter_map(|c| {
            let name = util::basename(c.trim_end_matches('/')).to_lowercase();
            let score = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else {
                let d = util::edit_distance(&name, &q);
                if d > max_dist {
                    return None;
                }
                3 + d
            };
            Some((score, c.len(), c))
        })
        .collect();
    scored.sort();
    scored.dedup_by(|a, b| a.2 == b.2);
    scored.into_iter().take(limit).map(|s| s.2).collect()
}

/// Lets the user pick a file with fzf. `Ok(None)` if fzf found nothing.
fn pick_with_fzf(query: &str, files: &[String]) -> Result<Option<String>> {
    let mut child = Command::new("fzf")
        .args([
            "--query",
            query,
            "--exit-0",
            "--prompt",
            "openrun> ",
            "--header",
        ])
        .arg(format!("not found: {query}"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // fzf may exit early; a broken pipe is fine.
        let _ = stdin.write_all(files.join("\n").as_bytes());
    }
    let out = child.wait_with_output()?;
    match out.status.code() {
        Some(0) => {
            let s = String::from_utf8_lossy(&out.stdout)
                .trim_end_matches('\n')
                .to_string();
            Ok((!s.is_empty()).then_some(s))
        }
        Some(130) => Err(Error {
            msg: String::new(),
            code: 130,
        }),
        _ => Ok(None),
    }
}

pub enum Outcome {
    /// The user picked this target in fzf.
    Picked(String),
    /// Similar names to show.
    Suggestions(Vec<String>),
}

/// Called when a target does not exist: lets the user pick with fzf (if available and
/// interactive), otherwise returns similar names.
pub fn not_found(query: &str, enabled: bool, interactive: bool) -> Result<Outcome> {
    if !enabled {
        return Ok(Outcome::Suggestions(vec![]));
    }
    let files = walk(query.starts_with('.'));
    if interactive
        && util::isatty(0)
        && util::isatty(2)
        && util::which("fzf").is_some()
        && let Some(pick) = pick_with_fzf(query, &files)?
    {
        return Ok(Outcome::Picked(pick));
    }
    let mut candidates = files;
    if !query.contains('/') {
        candidates.extend(util::path_commands());
    }
    Ok(Outcome::Suggestions(suggestions(query, candidates, 5)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_suggestions() {
        let c = vec![
            "firefox".to_string(),
            "src/fire.txt".into(),
            "notes.md".into(),
            "xfirefoxx".into(),
        ];
        assert_eq!(suggestions("fierfox", c.clone(), 5), vec!["firefox"]);
        assert_eq!(
            suggestions("fire", c, 3),
            vec!["firefox", "src/fire.txt", "xfirefoxx"]
        );
    }
}
