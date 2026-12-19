//! Desktop entries (`*.desktop` files): lookup and `Exec=` expansion.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::err;
use crate::util::{self, Result};

#[derive(Debug, Clone, Default)]
pub struct DesktopEntry {
    /// Desktop file ID, e.g. `org.gnome.Loupe.desktop`.
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub exec: Option<String>,
    pub terminal: bool,
    pub icon: Option<String>,
    pub workdir: Option<String>,
    pub no_display: bool,
    pub hidden: bool,
    pub kind: String,
}

impl DesktopEntry {
    /// The program name of `Exec=`, e.g. `loupe`.
    pub fn binary(&self) -> Option<String> {
        let tokens = exec_tokens(self.exec.as_deref()?).ok()?;
        let mut it = tokens.iter();
        let mut first = it.next()?;
        if util::basename(first) == "env" {
            first = it.find(|t| !t.contains('=') && !t.starts_with('-'))?;
        }
        Some(util::basename(first).to_string())
    }
}

/// `$XDG_DATA_HOME` and `$XDG_DATA_DIRS`, in priority order.
pub fn data_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    match std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
        Some(p) if p.is_absolute() => out.push(p),
        _ => out.push(util::home().join(".local/share")),
    }
    let dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
    out.extend(dirs.split(':').filter(|s| !s.is_empty()).map(PathBuf::from));
    out
}

/// Unescapes a desktop entry string value (`\s`, `\n`, `\t`, `\r`, `\\`).
fn unescape_value(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => out.push(' '),
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

pub fn parse(path: &Path, id: &str) -> Option<DesktopEntry> {
    let text = fs::read_to_string(path).ok()?;
    parse_str(&text, path, id)
}

pub fn parse_str(text: &str, path: &Path, id: &str) -> Option<DesktopEntry> {
    let mut entry = DesktopEntry {
        id: id.to_string(),
        path: path.to_path_buf(),
        ..Default::default()
    };
    let mut in_main = false;
    let mut seen_main = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            seen_main |= in_main;
            continue;
        }
        if !in_main || line.starts_with('#') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let val = unescape_value(val.trim());
        match key.trim() {
            "Name" => entry.name = val,
            "Exec" => entry.exec = Some(val),
            "Terminal" => entry.terminal = val == "true",
            "Icon" => entry.icon = Some(val),
            "Path" => entry.workdir = Some(val).filter(|v| !v.is_empty()),
            "NoDisplay" => entry.no_display = val == "true",
            "Hidden" => entry.hidden = val == "true",
            "Type" => entry.kind = val,
            _ => {}
        }
    }
    seen_main.then_some(entry)
}

fn collect(dir: &Path, prefix: &str, out: &mut Vec<(String, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let Some(name) = e.file_name().to_str().map(str::to_string) else {
            continue;
        };
        if p.is_dir() {
            collect(&p, &format!("{prefix}{name}-"), out);
        } else if name.ends_with(".desktop") {
            out.push((format!("{prefix}{name}"), p));
        }
    }
}

/// All desktop files by ID; the first directory wins for duplicate IDs.
pub fn all_files() -> Vec<(String, PathBuf)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for dir in data_dirs() {
        let mut found = Vec::new();
        collect(&dir.join("applications"), "", &mut found);
        found.sort();
        for (id, p) in found {
            if seen.insert(id.clone()) {
                out.push((id, p));
            }
        }
    }
    out
}

/// All visible applications.
pub fn all_apps() -> Vec<DesktopEntry> {
    all_files()
        .into_iter()
        .filter_map(|(id, p)| parse(&p, &id))
        .filter(|e| !e.hidden && e.kind == "Application" && e.exec.is_some())
        .collect()
}

/// Finds an entry by its desktop file ID (`.desktop` suffix optional).
pub fn find_by_id(id: &str) -> Option<DesktopEntry> {
    let id = if id.ends_with(".desktop") {
        id.to_string()
    } else {
        format!("{id}.desktop")
    };
    for dir in data_dirs() {
        let p = dir.join("applications").join(&id);
        if p.is_file() {
            return parse(&p, &id);
        }
    }
    let (id, p) = all_files().into_iter().find(|(i, _)| *i == id)?;
    parse(&p, &id)
}

/// Finds an app by ID, display name or program name (case-insensitive).
pub fn find_app(query: &str) -> Option<DesktopEntry> {
    if let Some(e) = find_by_id(query) {
        return Some(e);
    }
    let q = query.to_lowercase();
    let qid = q.trim_end_matches(".desktop").to_string();
    let apps = all_apps();
    apps.iter()
        .find(|e| e.id.to_lowercase().trim_end_matches(".desktop") == qid)
        .or_else(|| apps.iter().find(|e| e.name.to_lowercase() == q))
        .or_else(|| {
            apps.iter()
                .find(|e| e.binary().is_some_and(|b| b.to_lowercase() == q))
        })
        .cloned()
}

/// Splits an `Exec=` value into arguments (quoting rules of the desktop entry spec).
pub fn exec_tokens(exec: &str) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut has_token = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                has_token = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e @ ('"' | '`' | '$' | '\\')) => cur.push(e),
                            Some(e) => {
                                cur.push('\\');
                                cur.push(e);
                            }
                            None => return Err(err!("bad Exec line: {exec}")),
                        },
                        Some(ch) => cur.push(ch),
                        None => return Err(err!("unterminated quote in Exec line: {exec}")),
                    }
                }
            }
            ' ' | '\t' => {
                if has_token {
                    out.push(std::mem::take(&mut cur));
                    has_token = false;
                }
            }
            _ => {
                has_token = true;
                cur.push(c);
            }
        }
    }
    if has_token {
        out.push(cur);
    }
    if out.is_empty() {
        return Err(err!("empty Exec line"));
    }
    Ok(out)
}

/// A command built from a desktop entry.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub argv: Vec<String>,
    /// Position of the target in `argv`.
    pub target_index: Option<usize>,
}

/// Expands field codes. The target replaces `%f %F %u %U` (or is appended), extra args go last.
pub fn build_argv(entry: &DesktopEntry, target: Option<&str>, extra: &[String]) -> Result<Built> {
    let exec = entry
        .exec
        .as_deref()
        .ok_or_else(|| err!("{} has no Exec line", entry.id))?;
    let mut argv = Vec::new();
    let mut target_index = None;
    let mut used_target = false;
    for token in exec_tokens(exec)? {
        match token.as_str() {
            "%f" | "%F" | "%u" | "%U" => {
                if let Some(t) = target
                    && !used_target
                {
                    target_index = Some(argv.len());
                    argv.push(t.to_string());
                }
                used_target = true;
                continue;
            }
            "%i" => {
                if let Some(icon) = &entry.icon {
                    argv.push("--icon".into());
                    argv.push(icon.clone());
                }
                continue;
            }
            _ => {}
        }
        let mut s = String::new();
        let mut chars = token.chars();
        let mut inline_target = false;
        while let Some(c) = chars.next() {
            if c != '%' {
                s.push(c);
                continue;
            }
            match chars.next() {
                Some('%') => s.push('%'),
                Some('f' | 'F' | 'u' | 'U') => {
                    if let Some(t) = target.filter(|_| !used_target) {
                        s.push_str(t);
                        inline_target = true;
                    }
                    used_target = true;
                }
                Some('c') => s.push_str(&entry.name),
                Some('k') => s.push_str(&entry.path.to_string_lossy()),
                _ => {}
            }
        }
        if !s.is_empty() || token.is_empty() {
            if inline_target {
                target_index = Some(argv.len());
            }
            argv.push(s);
        }
    }
    if let (Some(t), false) = (target, used_target) {
        target_index = Some(argv.len());
        argv.push(t.to_string());
    }
    argv.extend(extra.iter().cloned());
    Ok(Built { argv, target_index })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(exec: &str) -> DesktopEntry {
        DesktopEntry {
            id: "x.desktop".into(),
            name: "X App".into(),
            exec: Some(exec.into()),
            icon: Some("x-icon".into()),
            ..Default::default()
        }
    }

    #[test]
    fn tokens_with_quotes() {
        assert_eq!(
            exec_tokens(r#"sh -c "echo \"hi\" \$HOME" %f"#).unwrap(),
            vec!["sh", "-c", "echo \"hi\" $HOME", "%f"]
        );
        assert_eq!(exec_tokens(r#"a "" b"#).unwrap(), vec!["a", "", "b"]);
        assert!(exec_tokens(r#"a "b"#).is_err());
    }

    #[test]
    fn build_replaces_field_codes() {
        let b = build_argv(&entry("loupe %U"), Some("/a.png"), &["--x".into()]).unwrap();
        assert_eq!(b.argv, vec!["loupe", "/a.png", "--x"]);
        assert_eq!(b.target_index, Some(1));

        let b = build_argv(&entry("app %i --name=%c %%"), Some("/f"), &[]).unwrap();
        assert_eq!(
            b.argv,
            vec!["app", "--icon", "x-icon", "--name=X App", "%", "/f"]
        );
        assert_eq!(b.target_index, Some(5));

        let b = build_argv(&entry("app --file=%f"), Some("/f"), &[]).unwrap();
        assert_eq!(b.argv, vec!["app", "--file=/f"]);

        let b = build_argv(&entry("app %F"), None, &[]).unwrap();
        assert_eq!(b.argv, vec!["app"]);
        assert_eq!(b.target_index, None);

        let b = build_argv(
            &entry("/usr/bin/flatpak run --command=loupe org.gnome.Loupe @@u %U @@"),
            Some("/a.png"),
            &[],
        )
        .unwrap();
        assert_eq!(b.argv[5], "/a.png");
    }

    #[test]
    fn parse_entry() {
        let text = "[Desktop Entry]\nName=Htop\nExec=htop\nTerminal=true\nType=Application\n[Desktop Action x]\nName=Other\n";
        let e = parse_str(text, Path::new("/x/htop.desktop"), "htop.desktop").unwrap();
        assert_eq!(e.name, "Htop");
        assert!(e.terminal);
        assert_eq!(e.binary().as_deref(), Some("htop"));
        let e = entry("env FOO=1 /usr/bin/thing %u");
        assert_eq!(e.binary().as_deref(), Some("thing"));
    }
}
