//! Shell completion: the scripts and the `openrun __complete` helper they call.
//!
//! The helper prints one candidate per line (`value<TAB>description`), plus two markers:
//! `@files` (the shell should complete file names) and `@delegate N` (complete as if the
//! command line started at word N, so programs get their own completions).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use crate::cli::Shell;
use crate::config::{self, Mode, RuleKind};
use crate::desktop;
use crate::util;

pub const FISH: &str = include_str!("../completions/openrun.fish");
pub const FISH_OPEN: &str = include_str!("../completions/open-function.fish");
pub const BASH: &str = include_str!("../completions/openrun.bash");
pub const ZSH: &str = include_str!("../completions/openrun.zsh");

pub fn script(shell: Shell) -> &'static str {
    match shell {
        Shell::Bash => BASH,
        Shell::Zsh => ZSH,
        Shell::Fish => FISH,
        Shell::FishOpen => FISH_OPEN,
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Expect {
    App,
    Type,
    Command,
    Unset,
}

const OPEN_FLAGS: &[(&str, &str, &str)] = &[
    ("-a", "--app", "open with this app"),
    ("-n", "--dry-run", "show what would happen"),
    ("-r", "--reveal", "show the file in the file manager"),
    ("-t", "--tab", "run in a new terminal tab (experimental)"),
    (
        "-w",
        "--window",
        "run in a new terminal window (experimental)",
    ),
    ("-m", "--multi", "every argument is a target"),
    ("-d", "--default", "set the command for a type"),
    ("-u", "--unset", "remove the command for a type"),
    ("-l", "--list", "list rules"),
    ("-h", "--help", "show help"),
    ("-V", "--version", "show version"),
];

const RUN_FLAGS: &[(&str, &str, &str)] = &[
    ("-a", "--app", "run with this app"),
    ("-n", "--dry-run", "show what would happen"),
    ("-d", "--default", "set the command for a type"),
    ("-u", "--unset", "remove the command for a type"),
    ("-l", "--list", "list rules"),
    ("-h", "--help", "show help"),
    ("-V", "--version", "show version"),
];

fn filter(items: impl IntoIterator<Item = (String, String)>, cur: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    items
        .into_iter()
        .filter(|(v, _)| v.starts_with(cur) && seen.insert(v.clone()))
        .map(|(v, d)| if d.is_empty() { v } else { format!("{v}\t{d}") })
        .collect()
}

fn flags(mode: Mode, cur: &str) -> Vec<String> {
    let list = if mode == Mode::Open {
        OPEN_FLAGS
    } else {
        RUN_FLAGS
    };
    let mut out = Vec::new();
    for (short, long, desc) in list {
        if !cur.starts_with("--") {
            out.push((short.to_string(), desc.to_string()));
        }
        out.push((long.to_string(), desc.to_string()));
    }
    filter(out, cur)
}

fn commands(cur: &str) -> Vec<(String, String)> {
    if cur.is_empty() || cur.contains('/') {
        return vec![];
    }
    util::path_commands()
        .into_iter()
        .filter(|c| c.starts_with(cur))
        .map(|c| (c, "program".to_string()))
        .collect()
}

fn apps(cur: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for e in desktop::all_apps().into_iter().filter(|e| !e.no_display) {
        if let Some(bin) = e.binary() {
            out.push((bin, e.name.clone()));
        }
        if cur.contains('.') {
            out.push((
                e.id.trim_end_matches(".desktop").to_string(),
                e.name.clone(),
            ));
        }
    }
    out.extend(commands(cur));
    out
}

fn mime_types() -> Vec<String> {
    let mut out = BTreeSet::new();
    for dir in desktop::data_dirs() {
        if let Ok(text) = fs::read_to_string(dir.join("mime/types")) {
            out.extend(text.lines().filter(|l| l.contains('/')).map(str::to_string));
        }
    }
    out.into_iter().collect()
}

fn types(mode: Mode, cur: &str) -> Vec<String> {
    let mut out: Vec<(String, String)> = Vec::new();
    if let Ok(cfg) = config::load() {
        let rules = cfg.rules(mode);
        out.extend(
            rules
                .ext
                .keys()
                .map(|k| (format!(".{k}"), "extension".into())),
        );
        out.extend(rules.mime.keys().map(|k| (k.clone(), "mime type".into())));
        out.extend(
            rules
                .scheme
                .keys()
                .map(|k| (format!("{k}:"), "URL scheme".into())),
        );
    }
    if cur.contains('/') {
        let major = cur.split('/').next().unwrap_or_default();
        out.push((format!("{major}/*"), "all of this type".into()));
        out.extend(mime_types().into_iter().map(|m| (m, "mime type".into())));
    } else {
        if let Ok(rd) = fs::read_dir(".") {
            for e in rd.flatten() {
                if let Some(ext) = util::ext_candidates(&e.path()).pop() {
                    out.push((format!(".{ext}"), "extension".into()));
                }
            }
        }
        for major in [
            "application/",
            "audio/",
            "image/",
            "inode/",
            "text/",
            "video/",
        ] {
            out.push((major.to_string(), "mime type".into()));
        }
        for scheme in ["http:", "https:", "mailto:", "magnet:", "ftp:", "file:"] {
            out.push((scheme.to_string(), "URL scheme".into()));
        }
    }
    filter(out, cur)
}

fn handler_values(cur: &str) -> Vec<String> {
    let mut out = vec![
        ("@terminal".to_string(), "run in a terminal".to_string()),
        ("@exec".into(), "execute the file itself".into()),
        ("@xdg".into(), "use the xdg-open default".into()),
    ];
    out.extend(apps(cur));
    filter(out, cur)
}

fn unset_values(mode: Mode, cur: &str) -> Vec<String> {
    let Ok(cfg) = config::load() else {
        return vec![];
    };
    let rules = cfg.rules(mode);
    let mut out = Vec::new();
    for (kind, map) in [
        (RuleKind::Ext, &rules.ext),
        (RuleKind::Mime, &rules.mime),
        (RuleKind::Scheme, &rules.scheme),
    ] {
        out.extend(
            map.iter()
                .map(|(k, v)| (config::display_key(kind, k), v.clone())),
        );
    }
    filter(out, cur)
}

fn targets(cur: &str) -> Vec<String> {
    let mut out = Vec::new();
    if !cur.contains(':') {
        if let Ok(cfg) = config::load() {
            out.extend(cfg.alias.iter().map(|(k, v)| (format!("{k}:"), v.clone())));
        }
        out.extend(commands(cur));
    }
    let mut lines = filter(out, cur);
    lines.push("@files".into());
    lines
}

/// Completion candidates. `words` is the command line up to the cursor, ending with the
/// (possibly empty) word being completed.
pub fn complete(words: &[String]) -> Vec<String> {
    let Some((cur, before)) = words.split_last() else {
        return vec![];
    };
    let Some(first) = before.first() else {
        return vec![];
    };
    let mut before: Vec<&str> = before.iter().map(String::as_str).collect();
    let mut offset = 0;
    let mut cmd = util::basename(first).to_string();
    if cmd == "openrun" {
        if before.len() == 1 {
            let subs = [
                ("open", "open files, folders, URLs and programs"),
                ("run", "run in this terminal"),
                ("init", "write an example config"),
                ("completions", "print a completion script"),
            ];
            return filter(
                subs.iter().map(|(a, b)| (a.to_string(), b.to_string())),
                cur,
            );
        }
        match before[1] {
            "open" | "run" => {
                cmd = before[1].to_string();
                offset = 1;
                before.remove(0);
            }
            "completions" => {
                let shells = ["bash", "zsh", "fish", "fish-open"];
                return if before.len() == 2 {
                    filter(shells.iter().map(|s| (s.to_string(), String::new())), cur)
                } else {
                    vec![]
                };
            }
            "init" => {
                return filter(
                    [(
                        "--force".to_string(),
                        "replace an existing config".to_string(),
                    )],
                    cur,
                );
            }
            _ => return vec![],
        }
    }
    let mode = if cmd == "run" { Mode::Run } else { Mode::Open };

    let mut expect: Option<Expect> = None;
    let mut multi = false;
    let mut after_dashes = false;
    let mut target_at = None;
    for (i, w) in before.iter().enumerate().skip(1) {
        if let Some(e) = expect.take() {
            if e == Expect::Type {
                expect = Some(Expect::Command);
            }
            continue;
        }
        if !after_dashes && *w == "--" {
            after_dashes = true;
            continue;
        }
        if !after_dashes && w.starts_with("--") {
            match *w {
                "--app" => expect = Some(Expect::App),
                "--default" => expect = Some(Expect::Type),
                "--unset" => expect = Some(Expect::Unset),
                "--multi" => multi = true,
                _ => {}
            }
            continue;
        }
        if !after_dashes && w.starts_with('-') && w.len() > 1 {
            let chars: Vec<char> = w[1..].chars().collect();
            for (j, c) in chars.iter().enumerate() {
                let last = j + 1 == chars.len();
                match c {
                    'm' => multi = true,
                    'a' | 'd' | 'u' => {
                        if last {
                            expect = Some(match c {
                                'a' => Expect::App,
                                'd' => Expect::Type,
                                _ => Expect::Unset,
                            });
                        }
                        break;
                    }
                    _ => {}
                }
            }
            continue;
        }
        if !multi {
            target_at = Some(i);
            break;
        }
    }

    if let Some(e) = expect {
        return match e {
            Expect::App => filter(apps(cur), cur),
            Expect::Type => types(mode, cur),
            Expect::Command => handler_values(cur),
            Expect::Unset => unset_values(mode, cur),
        };
    }
    if let Some(i) = target_at {
        let target = util::expand_tilde(before[i]);
        let p = Path::new(&target);
        let is_program =
            !target.contains(':') && (util::which(&target).is_some() || util::is_executable(p));
        if p.is_dir() || (p.exists() && !util::is_executable(p)) || !is_program {
            return vec!["@files".into()];
        }
        return vec![format!("@delegate {}", i + offset)];
    }
    if cur.starts_with('-') && !after_dashes {
        return flags(mode, cur);
    }
    targets(cur)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn flags_complete() {
        let out = complete(&w(&["open", "--re"]));
        assert_eq!(out, vec!["--reveal\tshow the file in the file manager"]);
        let out = complete(&w(&["run", "-"]));
        assert!(out.iter().any(|l| l.starts_with("-a\t")));
        assert!(!out.iter().any(|l| l.starts_with("--tab")));
    }

    #[test]
    fn values_after_default() {
        let out = complete(&w(&["open", "-d", ".exe", "@te"]));
        assert_eq!(out, vec!["@terminal\trun in a terminal"]);
        let out = complete(&w(&["open", "--default", "https"]));
        assert_eq!(out, vec!["https:\tURL scheme"]);
    }

    #[test]
    fn delegates_after_program() {
        let out = complete(&w(&["run", "-n", "sh", "-"]));
        assert_eq!(out, vec!["@delegate 2"]);
        let out = complete(&w(&["openrun", "run", "sh", ""]));
        assert_eq!(out, vec!["@delegate 2"]);
        let out = complete(&w(&["open", "-m", "sh", ""]));
        assert_eq!(out.last().unwrap(), "@files");
    }

    #[test]
    fn subcommands() {
        assert_eq!(
            complete(&w(&["openrun", "in"])),
            vec!["init\twrite an example config"]
        );
        assert_eq!(
            complete(&w(&["openrun", "completions", "f"])),
            vec!["fish", "fish-open"]
        );
    }
}
