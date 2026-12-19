//! `file:line[:column]` targets: how editors jump to a line.

use std::path::Path;

use crate::config::Config;

/// Splits `path:line[:col]` if `path` exists and the full string is not a file itself.
pub fn parse_file_line(s: &str) -> Option<(String, u32, Option<u32>)> {
    if Path::new(s).exists() {
        return None;
    }
    let mut parts = s.rsplitn(3, ':');
    let last = parts.next()?;
    let middle = parts.next()?;
    let rest = parts.next();
    let (path, line, col) = match (rest, middle.parse::<u32>(), last.parse::<u32>()) {
        (Some(path), Ok(line), Ok(col)) if Path::new(path).exists() => {
            (path.to_string(), line, Some(col))
        }
        _ => {
            let line: u32 = last.parse().ok()?;
            let path = match rest {
                Some(r) => format!("{r}:{middle}"),
                None => middle.to_string(),
            };
            (path, line, None)
        }
    };
    (!path.is_empty() && Path::new(&path).is_file()).then_some((path, line, col))
}

/// Argument template for an editor program. `{file}`, `{line}` and `{col}` are filled in.
pub fn line_template(binary: &str, cfg: &Config) -> Option<Vec<String>> {
    if let Some(e) = cfg.editors.get(binary)
        && !e.line.is_empty()
    {
        return Some(e.line.clone());
    }
    let t: &[&str] = match binary {
        "code" | "code-oss" | "codium" | "vscodium" | "cursor" | "windsurf" => {
            &["-g", "{file}:{line}:{col}"]
        }
        "vim" | "nvim" | "vi" | "gvim" | "nano" | "gedit" | "xed" | "pluma" | "kak" | "ne" => {
            &["+{line}", "{file}"]
        }
        "micro" | "emacs" | "emacsclient" => &["+{line}:{col}", "{file}"],
        "hx" | "helix" | "zed" | "zeditor" | "subl" | "sublime_text" => &["{file}:{line}:{col}"],
        "kate" | "kwrite" => &["--line", "{line}", "--column", "{col}", "{file}"],
        _ => return None,
    };
    Some(t.iter().map(|s| s.to_string()).collect())
}

pub fn fill(template: &[String], file: &str, line: u32, col: Option<u32>) -> Vec<String> {
    let col = col.unwrap_or(1).to_string();
    let line = line.to_string();
    template
        .iter()
        .map(|t| {
            t.replace("{file}", file)
                .replace("{line}", &line)
                .replace("{col}", &col)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_line_parsing() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("main.rs");
        std::fs::write(&f, "x").unwrap();
        let fs = f.to_string_lossy();
        assert_eq!(
            parse_file_line(&format!("{fs}:42")),
            Some((fs.to_string(), 42, None))
        );
        assert_eq!(
            parse_file_line(&format!("{fs}:42:7")),
            Some((fs.to_string(), 42, Some(7)))
        );
        assert_eq!(parse_file_line(&format!("{fs}:x")), None);
        assert_eq!(parse_file_line("/nonexistent/file:3"), None);
        assert_eq!(parse_file_line(&fs), None);
    }

    #[test]
    fn templates() {
        let cfg = Config::default();
        let t = line_template("nvim", &cfg).unwrap();
        assert_eq!(fill(&t, "a.rs", 3, None), vec!["+3", "a.rs"]);
        let t = line_template("code", &cfg).unwrap();
        assert_eq!(fill(&t, "a.rs", 3, Some(9)), vec!["-g", "a.rs:3:9"]);
        assert!(line_template("unknown-editor", &cfg).is_none());
    }
}
