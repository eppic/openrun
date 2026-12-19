//! Terminal emulators: detection and how to start a command in a new window or tab.
//!
//! Tab support is experimental: each terminal has its own way to do it, and some can't.

use std::fs;
use std::path::Path;

use crate::config::Config;
use crate::err;
use crate::util::{self, Result};

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    /// Process names that identify this terminal.
    pub detect: Vec<String>,
    /// Template for a new window. `{cmd}` expands to the command and its arguments,
    /// `{cmd_str}` to the command as one shell-quoted string, `{cwd}` to the directory.
    pub window: Vec<String>,
    /// Template for a new tab, if the terminal supports it.
    pub tab: Option<Vec<String>>,
}

fn p(name: &str, detect: &[&str], window: &[&str], tab: Option<&[&str]>) -> Profile {
    let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
    Profile {
        name: name.into(),
        detect: v(detect),
        window: v(window),
        tab: tab.map(v),
    }
}

/// Built-in terminal profiles.
pub fn builtin() -> Vec<Profile> {
    vec![
        p(
            "kitty",
            &["kitty"],
            &["kitty", "--directory", "{cwd}", "{cmd}"],
            Some(&[
                "kitty",
                "@",
                "launch",
                "--type=tab",
                "--cwd",
                "{cwd}",
                "{cmd}",
            ]),
        ),
        p(
            "wezterm",
            &["wezterm", "wezterm-gui", "wezterm-mux-server"],
            &["wezterm", "start", "--cwd", "{cwd}", "--", "{cmd}"],
            Some(&["wezterm", "cli", "spawn", "--cwd", "{cwd}", "--", "{cmd}"]),
        ),
        p(
            "ghostty",
            &["ghostty"],
            &["ghostty", "--working-directory={cwd}", "-e", "{cmd}"],
            Some(&[
                "ghostty",
                "+new-tab",
                "--working-directory={cwd}",
                "-e",
                "{cmd}",
            ]),
        ),
        p(
            "konsole",
            &["konsole"],
            &["konsole", "--workdir", "{cwd}", "-e", "{cmd}"],
            Some(&["konsole", "--new-tab", "--workdir", "{cwd}", "-e", "{cmd}"]),
        ),
        p(
            "gnome-terminal",
            &["gnome-terminal", "gnome-terminal-server", "gnome-terminal-"],
            &[
                "gnome-terminal",
                "--window",
                "--working-directory={cwd}",
                "--",
                "{cmd}",
            ],
            Some(&[
                "gnome-terminal",
                "--tab",
                "--working-directory={cwd}",
                "--",
                "{cmd}",
            ]),
        ),
        p(
            "ptyxis",
            &["ptyxis", "ptyxis-agent"],
            &[
                "ptyxis",
                "--new-window",
                "--working-directory={cwd}",
                "--",
                "{cmd}",
            ],
            Some(&[
                "ptyxis",
                "--tab",
                "--working-directory={cwd}",
                "--",
                "{cmd}",
            ]),
        ),
        p(
            "xfce4-terminal",
            &["xfce4-terminal"],
            &["xfce4-terminal", "--working-directory={cwd}", "-x", "{cmd}"],
            Some(&[
                "xfce4-terminal",
                "--tab",
                "--working-directory={cwd}",
                "-x",
                "{cmd}",
            ]),
        ),
        p(
            "tilix",
            &["tilix"],
            &["tilix", "--working-directory={cwd}", "-e", "{cmd_str}"],
            Some(&[
                "tilix",
                "--action=app-new-session",
                "--working-directory={cwd}",
                "-e",
                "{cmd_str}",
            ]),
        ),
        p(
            "kgx",
            &["kgx", "gnome-console"],
            &["kgx", "--working-directory={cwd}", "-e", "{cmd}"],
            None,
        ),
        p(
            "blackbox-terminal",
            &["blackbox-terminal", "blackbox", "blackbox-termin"],
            &[
                "blackbox-terminal",
                "--working-directory",
                "{cwd}",
                "--",
                "{cmd}",
            ],
            None,
        ),
        p(
            "cosmic-term",
            &["cosmic-term"],
            &["cosmic-term", "-e", "{cmd}"],
            None,
        ),
        p(
            "foot",
            &["foot", "footclient"],
            &["foot", "--working-directory={cwd}", "{cmd}"],
            None,
        ),
        p(
            "alacritty",
            &["alacritty"],
            &["alacritty", "--working-directory", "{cwd}", "-e", "{cmd}"],
            None,
        ),
        p(
            "starch-console",
            &["starch-console"],
            &["starch-console", "-e", "{cmd}"],
            Some(&["starch-console", "--new-tab", "-e", "{cmd}"]),
        ),
        p(
            "xdg-terminal-exec",
            &[],
            &["xdg-terminal-exec", "{cmd}"],
            None,
        ),
    ]
}

/// Built-in profiles merged with `[terminals.<name>]` from the config.
pub fn profiles(cfg: &Config) -> Vec<Profile> {
    let mut list = builtin();
    for (name, tc) in &cfg.terminals {
        if let Some(existing) = list.iter_mut().find(|p| &p.name == name) {
            if let Some(w) = &tc.window {
                existing.window = w.clone();
            }
            if tc.tab.is_some() {
                existing.tab = tc.tab.clone();
            }
            existing.detect.extend(tc.detect.iter().cloned());
        } else if let Some(w) = &tc.window {
            let mut detect = tc.detect.clone();
            if detect.is_empty() {
                detect.push(name.clone());
            }
            // User profiles go first so they win detection.
            list.insert(
                0,
                Profile {
                    name: name.clone(),
                    detect,
                    window: w.clone(),
                    tab: tc.tab.clone(),
                },
            );
        }
    }
    list
}

fn generic(bin: &str) -> Profile {
    Profile {
        name: util::basename(bin).to_string(),
        detect: vec![],
        window: vec![bin.to_string(), "-e".into(), "{cmd}".into()],
        tab: None,
    }
}

fn by_name(list: &[Profile], name: &str) -> Option<Profile> {
    let base = util::basename(name);
    list.iter()
        .find(|p| p.name == base || p.detect.iter().any(|d| d == base))
        .cloned()
}

/// Name and parent PID of a process, from `/proc`.
fn proc_info(pid: u32) -> Option<(Vec<String>, u32)> {
    let mut names = Vec::new();
    if let Ok(exe) = fs::read_link(format!("/proc/{pid}/exe"))
        && let Some(n) = exe.file_name().and_then(|n| n.to_str())
    {
        names.push(n.to_string());
    }
    if let Ok(comm) = fs::read_to_string(format!("/proc/{pid}/comm")) {
        names.push(comm.trim().to_string());
    }
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after = &stat[stat.rfind(')')? + 2..];
    let ppid = after.split_whitespace().nth(1)?.parse().ok()?;
    Some((names, ppid))
}

/// The terminal openrun is running in, found by walking up the parent processes.
fn detect_parent(list: &[Profile]) -> Option<Profile> {
    let mut pid = std::os::unix::process::parent_id();
    for _ in 0..64 {
        if pid <= 1 {
            return None;
        }
        let (names, ppid) = proc_info(pid)?;
        for n in &names {
            if let Some(p) = list.iter().find(|p| p.detect.iter().any(|d| d == n)) {
                return Some(p.clone());
            }
        }
        pid = ppid;
    }
    None
}

/// Picks the terminal: `$OPENRUN_TERMINAL`, the one we run in, `settings.terminal`,
/// `$TERMINAL`, `xdg-terminal-exec`, then the first known terminal that is installed.
pub fn choose(cfg: &Config) -> Result<(Profile, &'static str)> {
    let list = profiles(cfg);
    if let Ok(t) = std::env::var("OPENRUN_TERMINAL")
        && !t.is_empty()
    {
        return Ok((
            by_name(&list, &t).unwrap_or_else(|| generic(&t)),
            "$OPENRUN_TERMINAL",
        ));
    }
    if let Some(p) = detect_parent(&list) {
        return Ok((p, "detected from parent process"));
    }
    if let Some(t) = cfg.settings.terminal.as_deref().filter(|t| !t.is_empty()) {
        return Ok((
            by_name(&list, t).unwrap_or_else(|| generic(t)),
            "settings.terminal",
        ));
    }
    if let Ok(t) = std::env::var("TERMINAL")
        && !t.is_empty()
    {
        return Ok((
            by_name(&list, &t).unwrap_or_else(|| generic(&t)),
            "$TERMINAL",
        ));
    }
    if util::which("xdg-terminal-exec").is_some()
        && let Some(p) = by_name(&list, "xdg-terminal-exec")
    {
        return Ok((p, "xdg-terminal-exec"));
    }
    list.into_iter()
        .find(|p| p.window.first().is_some_and(|b| util::which(b).is_some()))
        .map(|p| (p, "first installed terminal"))
        .ok_or_else(|| err!("no terminal found; set `terminal` in [settings] of the config"))
}

/// Fills a terminal template.
pub fn expand(template: &[String], cmd: &[String], cwd: &Path) -> Vec<String> {
    let cwd = cwd.to_string_lossy();
    let mut out = Vec::new();
    for t in template {
        match t.as_str() {
            "{cmd}" => out.extend(cmd.iter().cloned()),
            "{cmd_str}" => out.push(util::shell_join(cmd)),
            _ => out.push(t.replace("{cwd}", &cwd)),
        }
    }
    out
}

/// Wraps a command so the terminal stays open until Enter is pressed.
pub fn hold(cmd: &[String]) -> Vec<String> {
    let script = r#""$@"; status=$?; printf '\n[openrun] exited with status %s. Press Enter to close.' "$status"; read -r _"#;
    let mut out = vec![
        "sh".to_string(),
        "-c".into(),
        script.into(),
        "openrun-hold".into(),
    ];
    out.extend(cmd.iter().cloned());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::TerminalConfig;

    #[test]
    fn expand_template() {
        let t: Vec<String> = ["term", "--dir={cwd}", "-e", "{cmd}"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let out = expand(&t, &["ls".into(), "-la".into()], Path::new("/tmp"));
        assert_eq!(out, vec!["term", "--dir=/tmp", "-e", "ls", "-la"]);
        let t = vec!["tilix".to_string(), "-e".into(), "{cmd_str}".into()];
        assert_eq!(
            expand(&t, &["echo".into(), "a b".into()], Path::new("/")),
            vec!["tilix", "-e", "echo 'a b'"]
        );
    }

    #[test]
    fn config_overrides_profiles() {
        let mut cfg = Config::default();
        cfg.terminals.insert(
            "starch-console".into(),
            TerminalConfig {
                tab: Some(vec!["sc".into(), "--tab".into(), "{cmd}".into()]),
                ..Default::default()
            },
        );
        cfg.terminals.insert(
            "myterm".into(),
            TerminalConfig {
                window: Some(vec!["myterm".into(), "{cmd}".into()]),
                ..Default::default()
            },
        );
        let list = profiles(&cfg);
        let sc = by_name(&list, "starch-console").unwrap();
        assert_eq!(sc.tab.unwrap()[1], "--tab");
        assert_eq!(sc.window[0], "starch-console");
        assert_eq!(list[0].name, "myterm");
        assert_eq!(
            by_name(&list, "/usr/bin/wezterm-gui").unwrap().name,
            "wezterm"
        );
    }

    #[test]
    fn hold_wraps() {
        let h = hold(&["./a.sh".into()]);
        assert_eq!(h[0], "sh");
        assert_eq!(h.last().unwrap(), "./a.sh");
    }
}
