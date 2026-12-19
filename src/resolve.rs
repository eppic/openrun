//! Decides what a target is and which command handles it.
//!
//! Order for `open`: config rules, built-in handling of programs, xdg-open defaults.
//! Order for `run`: run rules, programs and scripts, open rules, xdg-open defaults.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use crate::alias::{self, Expanded};
use crate::config::{Config, Mode, Rules};
use crate::desktop::{self, DesktopEntry};
use crate::editor;
use crate::err;
use crate::util::{self, Error, Result};
use crate::xdg;

/// Exit code used when a target does not exist.
pub const NOT_FOUND: i32 = 127;

#[derive(Debug, Clone)]
pub struct Launch {
    pub argv: Vec<String>,
    pub cwd: Option<PathBuf>,
    /// The program needs a terminal (`open` starts one, `run` already has one).
    pub terminal: bool,
    /// Why this command was chosen (shown by --dry-run).
    pub rule: String,
    /// Position of the target in `argv`.
    pub target_index: Option<usize>,
}

#[derive(Debug)]
pub enum Action {
    Launch(Launch),
    /// `run` on a directory: start a shell there (or run `args` there).
    Subshell {
        dir: PathBuf,
        args: Vec<String>,
    },
}

#[derive(Debug)]
pub struct Resolved {
    /// What the target turned out to be (shown by --dry-run).
    pub kind: String,
    pub action: Action,
}

pub struct Request<'a> {
    pub mode: Mode,
    pub app: Option<&'a str>,
    pub cfg: &'a Config,
}

/// A config value: a command, a desktop entry or one of the `@` actions.
#[derive(Debug, PartialEq)]
enum Handler {
    Command { template: String, terminal: bool },
    Exec { terminal: bool },
    Xdg,
    Desktop(String),
}

fn parse_handler(v: &str) -> Handler {
    let v = v.trim();
    if let Some(rest) = v.strip_prefix("@terminal")
        && (rest.is_empty() || rest.starts_with(char::is_whitespace))
    {
        let rest = rest.trim();
        return if rest.is_empty() {
            Handler::Exec { terminal: true }
        } else {
            Handler::Command {
                template: rest.to_string(),
                terminal: true,
            }
        };
    }
    match v {
        "@exec" => Handler::Exec { terminal: false },
        "@xdg" => Handler::Xdg,
        _ if v.ends_with(".desktop") && !v.contains(char::is_whitespace) => {
            Handler::Desktop(v.to_string())
        }
        _ => Handler::Command {
            template: v.to_string(),
            terminal: false,
        },
    }
}

/// Fills a command template: `{}` becomes the target, otherwise the target is appended.
fn from_template(
    template: &str,
    target: Option<&str>,
    args: &[String],
) -> Result<(Vec<String>, Option<usize>)> {
    let mut argv = Vec::new();
    let mut index = None;
    let mut used = false;
    for w in util::split_command(template)? {
        if w == "{}" {
            used = true;
            if let Some(t) = target {
                index = Some(argv.len());
                argv.push(t.to_string());
            }
        } else if w.contains("{}") {
            used = true;
            if target.is_some() {
                index = Some(argv.len());
            }
            argv.push(util::fill_placeholders(&w, &[("{}", target.unwrap_or(""))]));
        } else {
            argv.push(w);
        }
    }
    if let (Some(t), false) = (target, used) {
        index = Some(argv.len());
        argv.push(t.to_string());
    }
    argv.extend(args.iter().cloned());
    Ok((argv, index))
}

fn launch_entry(
    e: &DesktopEntry,
    target: Option<&str>,
    args: &[String],
    rule: String,
) -> Result<Launch> {
    let built = desktop::build_argv(e, target, args)?;
    Ok(Launch {
        argv: built.argv,
        cwd: e.workdir.as_ref().map(PathBuf::from),
        terminal: e.terminal,
        rule,
        target_index: built.target_index,
    })
}

/// A file or directory target.
struct FileCtx {
    /// The path as typed.
    display: String,
    abs: PathBuf,
    abs_str: String,
    mime: OnceCell<Option<String>>,
}

impl FileCtx {
    fn new(display: &str) -> Self {
        let abs = util::absolute(Path::new(display));
        let abs_str = abs.to_string_lossy().into_owned();
        FileCtx {
            display: display.to_string(),
            abs,
            abs_str,
            mime: OnceCell::new(),
        }
    }

    fn mime(&self) -> Option<&str> {
        self.mime
            .get_or_init(|| xdg::mime_type(&self.abs))
            .as_deref()
    }

    fn is_dir(&self) -> bool {
        self.abs.is_dir()
    }

    fn ext(&self) -> Option<String> {
        util::ext_candidates(&self.abs).pop()
    }

    /// An executable file the kernel can start: ELF or `#!` script.
    fn launchable(&self) -> bool {
        util::is_executable(&self.abs)
            && (util::is_elf(&self.abs) || util::shebang(&self.abs).is_some())
    }

    fn describe(&self) -> String {
        let kind = if self.is_dir() { "directory" } else { "file" };
        match self.mime.get().and_then(|m| m.as_deref()) {
            Some(m) => format!("{kind} {} ({m})", self.abs_str),
            None => format!("{kind} {}", self.abs_str),
        }
    }

    /// How to execute this file: directly, through its `#!` interpreter, or with `sh`.
    fn exec_argv(&self) -> Result<Vec<String>> {
        let p = util::exec_path(&self.display);
        if self.launchable() {
            return Ok(vec![p]);
        }
        if let Some(mut interp) = util::shebang(&self.abs) {
            interp.push(p);
            return Ok(interp);
        }
        let shell_like = self
            .mime()
            .is_some_and(|m| m == "application/x-shellscript" || m.starts_with("text/"));
        if shell_like
            && (util::is_executable(&self.abs) || self.mime() == Some("application/x-shellscript"))
        {
            return Ok(vec!["sh".into(), p]);
        }
        if util::is_elf(&self.abs) {
            return Err(err!(
                "{} is not executable (chmod +x {})",
                self.display,
                self.display
            ));
        }
        Err(err!(
            "{} is not a program (no #! line and not executable)",
            self.display
        ))
    }
}

fn rule_for_file(rules: &Rules, f: &FileCtx, section: &str) -> Option<(String, String)> {
    if !f.is_dir() {
        for e in util::ext_candidates(&f.abs) {
            if let Some(v) = rules.ext.get(&e) {
                return Some((format!("config [{section}.ext] {e}"), v.clone()));
            }
        }
    }
    let mime = f.mime()?;
    rules
        .for_mime(mime)
        .map(|(k, v)| (format!("config [{section}.mime] {k}"), v.to_string()))
}

/// Applies a config handler to a file. `None` means "use xdg".
fn handle_file(h: Handler, rule: String, f: &FileCtx, args: &[String]) -> Result<Option<Launch>> {
    let launch = match h {
        Handler::Xdg => return Ok(None),
        Handler::Command { template, terminal } => {
            let (argv, target_index) = from_template(&template, Some(&f.abs_str), args)?;
            Launch {
                argv,
                cwd: None,
                terminal,
                rule,
                target_index,
            }
        }
        Handler::Exec { terminal } if f.is_dir() => {
            let shell = std::env::var("SHELL").unwrap_or_else(|_| "sh".into());
            Launch {
                argv: vec![shell],
                cwd: Some(f.abs.clone()),
                terminal,
                rule,
                target_index: None,
            }
        }
        Handler::Exec { terminal } => {
            let mut argv = f.exec_argv()?;
            argv.extend(args.iter().cloned());
            Launch {
                argv,
                cwd: None,
                terminal,
                rule,
                target_index: None,
            }
        }
        Handler::Desktop(id) => {
            let e =
                desktop::find_by_id(&id).ok_or_else(|| err!("desktop entry not found: {id}"))?;
            launch_entry(&e, Some(&f.abs_str), args, rule)?
        }
    };
    Ok(Some(launch))
}

fn xdg_launch(mime: &str, target: &str, args: &[String]) -> Result<Option<Launch>> {
    let Some(id) = xdg::default_app(mime) else {
        return Ok(None);
    };
    let e =
        desktop::find_by_id(&id).ok_or_else(|| err!("default app for {mime} not found: {id}"))?;
    Ok(Some(launch_entry(
        &e,
        Some(target),
        args,
        format!("xdg default for {mime} ({id})"),
    )?))
}

/// The app given with `-a`: a command (template allowed) or a desktop entry.
fn app_launch(app: &str, target: Option<&str>, args: &[String]) -> Result<Launch> {
    let h = parse_handler(app);
    if let Handler::Command { template, terminal } = &h {
        let first = util::split_command(template)?.remove(0);
        if util::which(&first).is_some() {
            let (argv, target_index) = from_template(template, target, args)?;
            return Ok(Launch {
                argv,
                cwd: None,
                terminal: *terminal,
                rule: "app from --app".into(),
                target_index,
            });
        }
    }
    if let Handler::Exec { .. } | Handler::Xdg = h {
        return Err(Error::usage(format!(
            "--app needs a program or desktop entry, not {app}"
        )));
    }
    let e = desktop::find_app(app).ok_or_else(|| err!("app not found: {app}"))?;
    launch_entry(&e, target, args, format!("app from --app ({})", e.id))
}

/// Starts the app given with `-a` without a target.
pub fn app_only(app: &str) -> Result<Launch> {
    app_launch(app, None, &[])
}

fn resolve_file(req: &Request, f: &FileCtx, args: &[String]) -> Result<Action> {
    if let Some(app) = req.app {
        return Ok(Action::Launch(app_launch(app, Some(&f.abs_str), args)?));
    }
    let launch = match req.mode {
        Mode::Open => open_file(req.cfg, f, args)?,
        Mode::Run => match run_file(req.cfg, f, args)? {
            Some(l) => l,
            None => {
                return Ok(Action::Subshell {
                    dir: f.abs.clone(),
                    args: args.to_vec(),
                });
            }
        },
    };
    Ok(Action::Launch(launch))
}

fn open_file(cfg: &Config, f: &FileCtx, args: &[String]) -> Result<Launch> {
    let mut skip_builtin = false;
    if let Some((rule, v)) = rule_for_file(&cfg.open, f, "open") {
        match handle_file(parse_handler(&v), rule, f, args)? {
            Some(l) => return Ok(l),
            None => skip_builtin = true,
        }
    }
    if !skip_builtin && !f.is_dir() {
        if f.ext().as_deref() == Some("desktop")
            && let Some(e) = desktop::parse(&f.abs, &f.display)
        {
            return launch_entry(&e, None, args, "built-in: desktop entry".into());
        }
        let program_ext = matches!(f.ext().as_deref(), None | Some("appimage" | "run" | "bin"));
        if program_ext && f.launchable() {
            let mut argv = vec![util::exec_path(&f.display)];
            argv.extend(args.iter().cloned());
            return Ok(Launch {
                argv,
                cwd: None,
                terminal: false,
                rule: "built-in: program".into(),
                target_index: None,
            });
        }
        if f.ext().as_deref() == Some("appimage") && !util::is_executable(&f.abs) {
            return Err(err!(
                "{} is not executable (chmod +x {})",
                f.display,
                f.display
            ));
        }
    }
    let mime = f.mime().unwrap_or("application/octet-stream").to_string();
    if let Some(l) = xdg_launch(&mime, &f.abs_str, args)? {
        return Ok(l);
    }
    if f.launchable() {
        let mut argv = vec![util::exec_path(&f.display)];
        argv.extend(args.iter().cloned());
        return Ok(Launch {
            argv,
            cwd: None,
            terminal: false,
            rule: "built-in: program".into(),
            target_index: None,
        });
    }
    let hint = match f.ext() {
        Some(e) => format!("open -d .{e} <command>"),
        None => format!("open -d {mime} <command>"),
    };
    Err(err!(
        "no app found for {} ({mime}); set one with: {hint}",
        f.display
    ))
}

/// `None` means: directory without a rule, start a subshell.
fn run_file(cfg: &Config, f: &FileCtx, args: &[String]) -> Result<Option<Launch>> {
    let mut only_xdg = false;
    if let Some((rule, v)) = rule_for_file(&cfg.run, f, "run") {
        match handle_file(parse_handler(&v), rule, f, args)? {
            Some(l) => return Ok(Some(l)),
            None => only_xdg = true,
        }
    }
    if !only_xdg {
        if f.is_dir() {
            return Ok(None);
        }
        if f.ext().as_deref() == Some("desktop")
            && let Some(e) = desktop::parse(&f.abs, &f.display)
        {
            return Ok(Some(launch_entry(
                &e,
                None,
                args,
                "built-in: desktop entry".into(),
            )?));
        }
        let script = util::shebang(&f.abs).is_some()
            || f.mime() == Some("application/x-shellscript")
            || (util::is_executable(&f.abs) && f.mime().is_some_and(|m| m.starts_with("text/")));
        if f.launchable() || script {
            let mut argv = f.exec_argv()?;
            argv.extend(args.iter().cloned());
            let rule = if f.launchable() {
                "built-in: program"
            } else {
                "built-in: script"
            };
            return Ok(Some(Launch {
                argv,
                cwd: None,
                terminal: true,
                rule: rule.into(),
                target_index: None,
            }));
        }
        if let Some((rule, v)) = rule_for_file(&cfg.open, f, "open")
            && let Some(l) = handle_file(parse_handler(&v), rule, f, args)?
        {
            return Ok(Some(l));
        }
    }
    let mime = f.mime().unwrap_or("application/octet-stream").to_string();
    if let Some(l) = xdg_launch(&mime, &f.abs_str, args)? {
        return Ok(Some(l));
    }
    if util::is_elf(&f.abs) {
        return Err(err!(
            "{} is not executable (chmod +x {})",
            f.display,
            f.display
        ));
    }
    let hint = match f.ext() {
        Some(e) => format!("run -d .{e} <command>"),
        None => format!("run -d {mime} <command>"),
    };
    Err(err!(
        "don't know how to run {} ({mime}); set a command with: {hint}",
        f.display
    ))
}

/// Returns the URL scheme (lowercase) if the string starts with `scheme:`.
pub fn url_scheme(s: &str) -> Option<String> {
    let (scheme, _) = s.split_once(':')?;
    let valid = scheme.len() > 1
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    valid.then(|| scheme.to_lowercase())
}

fn is_url(s: &str, scheme: &str, cfg: &Config) -> bool {
    s[scheme.len() + 1..].starts_with("//")
        || cfg.open.scheme.contains_key(scheme)
        || cfg.run.scheme.contains_key(scheme)
        || xdg::default_app(&format!("x-scheme-handler/{scheme}")).is_some()
}

fn resolve_url(
    req: &Request,
    url: &str,
    scheme: &str,
    args: &[String],
    prefix: &str,
) -> Result<Resolved> {
    let kind = format!("{prefix}url {url}");
    if let Some(app) = req.app {
        return Ok(Resolved {
            kind,
            action: Action::Launch(app_launch(app, Some(url), args)?),
        });
    }
    let sections: Vec<(&str, &Rules)> = match req.mode {
        Mode::Open => vec![("open", &req.cfg.open)],
        Mode::Run => vec![("run", &req.cfg.run), ("open", &req.cfg.open)],
    };
    for (name, rules) in sections {
        let Some(v) = rules.scheme.get(scheme) else {
            continue;
        };
        let rule = format!("config [{name}.scheme] {scheme}");
        let launch = match parse_handler(v) {
            Handler::Xdg => break,
            Handler::Command { template, terminal } => {
                let (argv, target_index) = from_template(&template, Some(url), args)?;
                Launch {
                    argv,
                    cwd: None,
                    terminal,
                    rule,
                    target_index,
                }
            }
            Handler::Desktop(id) => {
                let e = desktop::find_by_id(&id)
                    .ok_or_else(|| err!("desktop entry not found: {id}"))?;
                launch_entry(&e, Some(url), args, rule)?
            }
            Handler::Exec { .. } => {
                return Err(err!("{rule}: @exec and @terminal need a command for URLs"));
            }
        };
        return Ok(Resolved {
            kind,
            action: Action::Launch(launch),
        });
    }
    let mime = format!("x-scheme-handler/{scheme}");
    match xdg_launch(&mime, url, args)? {
        Some(l) => Ok(Resolved {
            kind,
            action: Action::Launch(l),
        }),
        None => Err(err!(
            "no app found for {scheme}: URLs; set one with: {} -d {scheme}: <command>",
            req.mode.name()
        )),
    }
}

fn resolve_path(req: &Request, display: &str, args: &[String]) -> Result<Resolved> {
    let f = FileCtx::new(display);
    let action = resolve_file(req, &f, args)?;
    Ok(Resolved {
        kind: f.describe(),
        action,
    })
}

/// Opens a file at a line if the chosen app is a known editor.
fn resolve_file_line(
    req: &Request,
    path: &str,
    line: u32,
    col: Option<u32>,
    args: &[String],
) -> Result<Resolved> {
    let mut r = resolve_path(req, path, args)?;
    r.kind = format!("{} at line {line}", r.kind);
    if let Action::Launch(l) = &mut r.action
        && let Some(i) = l.target_index
    {
        let mut bin_pos = 0;
        if util::basename(&l.argv[0]) == "env" {
            bin_pos = l
                .argv
                .iter()
                .skip(1)
                .position(|a| !a.contains('=') && !a.starts_with('-'))
                .map_or(0, |p| p + 1);
        }
        let bin = util::basename(&l.argv[bin_pos]).to_string();
        match editor::line_template(&bin, req.cfg) {
            Some(t) => {
                let filled = editor::fill(&t, &l.argv[i], line, col);
                l.argv.splice(i..=i, filled);
                l.target_index = None;
                l.rule.push_str(&format!(", line {line} via {bin}"));
            }
            None => l.rule.push_str(&format!(
                ", line ignored: unknown editor {bin} (add [editors.{bin}])"
            )),
        }
    }
    Ok(r)
}

fn is_terminal_program(bin: &str) -> bool {
    desktop::all_apps()
        .iter()
        .any(|e| e.terminal && e.binary().as_deref() == Some(bin))
}

/// Resolves a target string plus its arguments.
pub fn resolve(req: &Request, target: &str, args: &[String]) -> Result<Resolved> {
    resolve_inner(req, target, args, true)
}

fn resolve_inner(
    req: &Request,
    target: &str,
    args: &[String],
    allow_split: bool,
) -> Result<Resolved> {
    let expanded = util::expand_tilde(target);
    let t = expanded.as_str();
    let path = Path::new(t);
    if !t.is_empty() && path.symlink_metadata().is_ok() {
        return resolve_path(req, t, args);
    }
    if allow_split
        && t.trim().contains(char::is_whitespace)
        && let Some(words) = shlex::split(t)
        && words.len() > 1
    {
        let mut new_args = words[1..].to_vec();
        new_args.extend(args.iter().cloned());
        return resolve_inner(req, &words[0], &new_args, false);
    }
    if let Some((file, line, col)) = editor::parse_file_line(t) {
        return resolve_file_line(req, &file, line, col, args);
    }
    if let Some((name, query, template)) = alias::split(t, &req.cfg.alias) {
        let mut q = query.to_string();
        if !args.is_empty() {
            if !q.is_empty() {
                q.push(' ');
            }
            q.push_str(&args.join(" "));
        }
        return match alias::expand(template, &q)? {
            Expanded::Url(url) => {
                let scheme = url_scheme(&url).unwrap_or_default();
                resolve_url(req, &url, &scheme, &[], &format!("alias {name}: "))
            }
            Expanded::Command(mut argv) => {
                let terminal = argv.first().is_some_and(|a| a == "@terminal");
                if terminal {
                    argv.remove(0);
                }
                if argv.is_empty() {
                    return Err(err!("alias {name} has an empty command"));
                }
                let launch = Launch {
                    argv,
                    cwd: None,
                    terminal,
                    rule: format!("alias {name}"),
                    target_index: None,
                };
                Ok(Resolved {
                    kind: format!("alias {name} ({q})"),
                    action: Action::Launch(launch),
                })
            }
        };
    }
    if let Some(scheme) = url_scheme(t)
        && is_url(t, &scheme, req.cfg)
    {
        if scheme == "file" {
            let p = util::url_decode(t.trim_start_matches("file://"));
            if Path::new(&p).exists() {
                return resolve_path(req, &p, args);
            }
        }
        return resolve_url(req, t, &scheme, args, "");
    }
    if let Some(app) = req.app {
        let launch = app_launch(app, Some(t), args)?;
        return Ok(Resolved {
            kind: format!("argument {t}"),
            action: Action::Launch(launch),
        });
    }
    if !t.is_empty() && !t.contains('/') {
        if let Some(p) = util::which(t) {
            let mut argv = vec![t.to_string()];
            argv.extend(args.iter().cloned());
            let mut rule = format!("program in PATH ({})", p.display());
            let terminal = req.mode == Mode::Open && is_terminal_program(t);
            if terminal {
                rule.push_str(", its desktop entry asks for a terminal");
            }
            let launch = Launch {
                argv,
                cwd: None,
                terminal,
                rule,
                target_index: None,
            };
            return Ok(Resolved {
                kind: format!("program {t}"),
                action: Action::Launch(launch),
            });
        }
        if let Some(e) = desktop::find_app(t) {
            let launch = launch_entry(&e, None, args, format!("desktop entry {}", e.id))?;
            return Ok(Resolved {
                kind: format!("app {} ({})", e.name, e.id),
                action: Action::Launch(launch),
            });
        }
    }
    Err(Error {
        msg: format!("not found: {t}"),
        code: NOT_FOUND,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handlers() {
        assert_eq!(parse_handler("@terminal"), Handler::Exec { terminal: true });
        assert_eq!(
            parse_handler("@terminal nvim"),
            Handler::Command {
                template: "nvim".into(),
                terminal: true
            }
        );
        assert_eq!(parse_handler("@exec"), Handler::Exec { terminal: false });
        assert_eq!(parse_handler("@xdg"), Handler::Xdg);
        assert_eq!(
            parse_handler("org.gnome.Loupe.desktop"),
            Handler::Desktop("org.gnome.Loupe.desktop".into())
        );
        assert_eq!(
            parse_handler("wine"),
            Handler::Command {
                template: "wine".into(),
                terminal: false
            }
        );
    }

    #[test]
    fn templates() {
        let (argv, i) = from_template("wine", Some("/x.exe"), &["-a".into()]).unwrap();
        assert_eq!(argv, vec!["wine", "/x.exe", "-a"]);
        assert_eq!(i, Some(1));
        let (argv, i) = from_template("app --file={} --x", Some("/f"), &[]).unwrap();
        assert_eq!(argv, vec!["app", "--file=/f", "--x"]);
        assert_eq!(i, Some(1));
    }

    #[test]
    fn schemes() {
        assert_eq!(url_scheme("https://x").as_deref(), Some("https"));
        assert_eq!(url_scheme("Mailto:a@b").as_deref(), Some("mailto"));
        assert_eq!(url_scheme("c:/x"), None);
        assert_eq!(url_scheme("no scheme"), None);
    }
}
