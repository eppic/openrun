//! openrun: `open` starts things in the background, `run` runs them in this terminal.
//! The binary decides what to do by the name it was called with.

mod alias;
mod cli;
mod complete;
mod config;
mod desktop;
mod editor;
mod fuzzy;
mod launch;
mod resolve;
mod terminal;
mod util;
mod xdg;

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::exit;

use clap::Parser;

use cli::{OpenCli, OpenrunCli, OpenrunCommand, RunCli};
use config::{Config, Mode, RuleKind};
use resolve::{Action, Launch, Request, Resolved};
use util::{Error, Result};

fn main() {
    let args: Vec<String> = match std::env::args_os().map(|a| a.into_string()).collect() {
        Ok(a) => a,
        Err(_) => {
            eprintln!("openrun: arguments must be valid UTF-8");
            exit(2);
        }
    };
    let name = args
        .first()
        .map(|a| util::basename(a).to_string())
        .unwrap_or_default();
    let code = match name.as_str() {
        "open" => open_main(args),
        "run" => run_main(args),
        _ => openrun_main(args),
    };
    exit(code);
}

fn report(prefix: &str, e: &Error) -> i32 {
    if !e.msg.is_empty() {
        eprintln!("{prefix}: {}", e.msg);
    }
    e.code
}

fn openrun_main(args: Vec<String>) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("open") => return open_main(args[1..].to_vec()),
        Some("run") => return run_main(args[1..].to_vec()),
        Some("__complete") => {
            let mut words = &args[2..];
            if words.first().is_some_and(|w| w == "--") {
                words = &words[1..];
            }
            for line in complete::complete(words) {
                println!("{line}");
            }
            return 0;
        }
        _ => {}
    }
    let cli = OpenrunCli::parse_from(args);
    let result = match cli.command {
        OpenrunCommand::Init { force } => config::init(force).map(|msg| println!("{msg}")),
        OpenrunCommand::Completions { shell } => {
            print!("{}", complete::script(shell));
            Ok(())
        }
        OpenrunCommand::Open { args } => return open_main([vec!["open".into()], args].concat()),
        OpenrunCommand::Run { args } => return run_main([vec!["run".into()], args].concat()),
        OpenrunCommand::Complete { words } => {
            complete::complete(&words)
                .iter()
                .for_each(|l| println!("{l}"));
            Ok(())
        }
    };
    match result {
        Ok(()) => 0,
        Err(e) => report("openrun", &e),
    }
}

/// Handles --default, --unset and --list. Returns `Some(exit code)` if one of them was used.
fn manage(mode: Mode, common: &cli::Common, has_target: bool) -> Result<Option<i32>> {
    let used =
        common.set_default.is_some() as u8 + common.unset.is_some() as u8 + common.list as u8;
    if used == 0 {
        return Ok(None);
    }
    if used > 1 || has_target {
        return Err(Error::usage(
            "--default, --unset and --list can't be combined with each other or a target",
        ));
    }
    if let Some(v) = &common.set_default {
        let (kind, key) = config::parse_type(&v[0])?;
        let command = v[1].trim();
        if command.is_empty() {
            return Err(Error::usage("the command must not be empty"));
        }
        if !command.starts_with('@')
            && !command.ends_with(".desktop")
            && let Ok(words) = util::split_command(command)
            && util::which(&words[0]).is_none()
        {
            eprintln!("{}: warning: {} is not in PATH", mode.name(), words[0]);
        }
        let path = config::set_rule(mode, kind, &key, command)?;
        println!(
            "{}: {} -> {}  (saved in {})",
            mode.name(),
            config::display_key(kind, &key),
            command,
            path.display()
        );
        return Ok(Some(0));
    }
    if let Some(t) = &common.unset {
        let (kind, key) = config::parse_type(t)?;
        if config::unset_rule(mode, kind, &key)? {
            println!(
                "{}: removed {}",
                mode.name(),
                config::display_key(kind, &key)
            );
            return Ok(Some(0));
        }
        return Err(Error::new(format!(
            "no rule for {} in [{}.{}]",
            config::display_key(kind, &key),
            mode.name(),
            kind.table()
        )));
    }
    print_list()?;
    Ok(Some(0))
}

fn print_list() -> Result<()> {
    let path = config::path();
    let cfg = config::load()?;
    if path.exists() {
        println!("config: {}", path.display());
    } else {
        println!(
            "config: {} (not created yet, see `openrun init`)",
            path.display()
        );
    }
    for mode in [Mode::Open, Mode::Run] {
        let rules = cfg.rules(mode);
        let mut lines = Vec::new();
        for (kind, map) in [
            (RuleKind::Ext, &rules.ext),
            (RuleKind::Mime, &rules.mime),
            (RuleKind::Scheme, &rules.scheme),
        ] {
            for (k, v) in map {
                lines.push(format!("  {:<22} {v}", config::display_key(kind, k)));
            }
        }
        println!("\n{} rules:", mode.name());
        if lines.is_empty() {
            println!("  (none)");
        }
        lines.iter().for_each(|l| println!("{l}"));
    }
    if !cfg.alias.is_empty() {
        println!("\naliases:");
        for (k, v) in &cfg.alias {
            println!("  {:<22} {v}", format!("{k}:"));
        }
    }
    println!();
    match terminal::choose(&cfg) {
        Ok((p, source)) => println!("terminal: {} ({source})", p.name),
        Err(e) => println!("terminal: {}", e.msg),
    }
    println!("everything else: xdg-open defaults (xdg-mime)");
    Ok(())
}

/// Resolves a target; if it does not exist, offers fzf or suggestions.
fn resolve_or_pick(
    req: &Request,
    target: &str,
    args: &[String],
    interactive: bool,
) -> Result<Resolved> {
    match resolve::resolve(req, target, args) {
        Err(e) if e.code == resolve::NOT_FOUND => {
            match fuzzy::not_found(target, req.cfg.settings.fuzzy, interactive)? {
                fuzzy::Outcome::Picked(p) => resolve::resolve(req, &p, args),
                fuzzy::Outcome::Suggestions(s) if !s.is_empty() => {
                    let list: String = s.iter().map(|x| format!("\n  {x}")).collect();
                    Err(Error {
                        msg: format!("{}\ndid you mean:{list}", e.msg),
                        code: e.code,
                    })
                }
                fuzzy::Outcome::Suggestions(_) => Err(e),
            }
        }
        other => other,
    }
}

fn print_plan(
    kind: &str,
    rule: &str,
    program: &[String],
    command: Option<&[String]>,
    mode: &str,
    cwd: Option<&Path>,
) {
    println!("target:  {kind}");
    println!("rule:    {rule}");
    println!("program: {}", util::shell_join(program));
    if let Some(c) = command {
        println!("command: {}", util::shell_join(c));
    }
    println!("mode:    {mode}");
    if let Some(d) = cwd {
        println!("cwd:     {}", d.display());
    }
}

// ----- open -----

struct OpenOpts {
    dry_run: bool,
    reveal: bool,
    tab: bool,
    window: bool,
}

fn open_main(args: Vec<String>) -> i32 {
    let cli = OpenCli::parse_from(args);
    match open_inner(cli) {
        Ok(code) => code,
        Err(e) => report("open", &e),
    }
}

fn read_stdin_targets() -> Result<Vec<String>> {
    let mut out = Vec::new();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        let line = line.trim();
        if !line.is_empty() {
            out.push(line.to_string());
        }
    }
    Ok(out)
}

fn open_inner(cli: OpenCli) -> Result<i32> {
    if let Some(code) = manage(Mode::Open, &cli.common, !cli.target.is_empty())? {
        return Ok(code);
    }
    let cfg = config::load()?;
    let req = Request {
        mode: Mode::Open,
        app: cli.common.app.as_deref(),
        cfg: &cfg,
    };
    let opts = OpenOpts {
        dry_run: cli.common.dry_run,
        reveal: cli.reveal,
        tab: cli.tab,
        window: cli.window,
    };

    let mut targets: Vec<(String, Vec<String>)> = Vec::new();
    let mut from_stdin = false;
    if cli.multi || cli.target.first().is_some_and(|t| t == "-") {
        for t in &cli.target {
            if t == "-" {
                from_stdin = true;
                targets.extend(read_stdin_targets()?.into_iter().map(|l| (l, vec![])));
            } else if cli.multi {
                targets.push((t.clone(), vec![]));
            } else {
                return Err(Error::usage(
                    "`open -` reads targets from stdin and takes no other arguments",
                ));
            }
        }
        if targets.is_empty() {
            return Err(Error::usage("no targets given"));
        }
    } else if cli.target.is_empty() {
        if let Some(app) = req.app {
            let launch = resolve::app_only(app)?;
            let r = Resolved {
                kind: format!("app {app}"),
                action: Action::Launch(launch),
            };
            return open_resolved(&req, &opts, r).map(|_| 0);
        }
        targets.push((".".into(), vec![]));
    } else {
        targets.push((cli.target[0].clone(), cli.target[1..].to_vec()));
    }

    let interactive = !opts.dry_run && !from_stdin;
    if targets.len() == 1 {
        let (t, a) = &targets[0];
        return open_one(&req, &opts, t, a, interactive).map(|_| 0);
    }
    let mut failed = false;
    for (i, (t, a)) in targets.iter().enumerate() {
        if opts.dry_run && i > 0 {
            println!();
        }
        if let Err(e) = open_one(&req, &opts, t, a, interactive) {
            report("open", &e);
            failed = true;
        }
    }
    Ok(failed as i32)
}

fn open_one(
    req: &Request,
    opts: &OpenOpts,
    target: &str,
    args: &[String],
    interactive: bool,
) -> Result<()> {
    if opts.reveal {
        let path = PathBuf::from(util::expand_tilde(target));
        if !path.exists() {
            return Err(Error {
                msg: format!("not found: {target}"),
                code: resolve::NOT_FOUND,
            });
        }
        if opts.dry_run {
            println!("target:  {}", util::absolute(&path).display());
            println!("mode:    reveal in file manager (org.freedesktop.FileManager1)");
            return Ok(());
        }
        match launch::reveal(&path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                eprintln!("open: {}; opening the folder instead", e.msg);
                let parent = util::absolute(&path)
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| "/".into());
                let r = resolve::resolve(req, &parent.to_string_lossy(), &[])?;
                return open_resolved(req, opts, r);
            }
        }
    }
    let r = resolve_or_pick(req, target, args, interactive)?;
    open_resolved(req, opts, r)
}

fn open_resolved(req: &Request, opts: &OpenOpts, r: Resolved) -> Result<()> {
    let launch = match r.action {
        Action::Launch(l) => l,
        Action::Subshell { .. } => return Err(Error::new("internal error: subshell in open")),
    };
    if launch.terminal || opts.tab || opts.window {
        return open_in_terminal(req.cfg, opts, &r.kind, &launch);
    }
    if opts.dry_run {
        print_plan(
            &r.kind,
            &launch.rule,
            &launch.argv,
            None,
            "background (detached)",
            launch.cwd.as_deref(),
        );
        return Ok(());
    }
    launch::spawn_detached(&launch.argv, launch.cwd.as_deref())
}

fn open_in_terminal(cfg: &Config, opts: &OpenOpts, kind: &str, l: &Launch) -> Result<()> {
    let (profile, source) = terminal::choose(cfg)?;
    let cwd = l
        .cwd
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| "/".into());
    let inner = if cfg.settings.hold {
        terminal::hold(&l.argv)
    } else {
        l.argv.clone()
    };
    if opts.tab {
        match &profile.tab {
            Some(tab) => {
                let argv = terminal::expand(tab, &inner, &cwd);
                let mode = format!("new tab in {} ({source}, experimental)", profile.name);
                if opts.dry_run {
                    print_plan(kind, &l.rule, &l.argv, Some(&argv), &mode, Some(&cwd));
                    return Ok(());
                }
                match launch::spawn_detached(&argv, Some(&cwd)) {
                    Ok(()) => return Ok(()),
                    Err(e) => eprintln!("open: opening a tab failed ({}); opening a window", e.msg),
                }
            }
            None => eprintln!("open: {} can't open tabs; opening a window", profile.name),
        }
    }
    let argv = terminal::expand(&profile.window, &inner, &cwd);
    if opts.dry_run {
        let mode = format!("new window of {} ({source})", profile.name);
        print_plan(kind, &l.rule, &l.argv, Some(&argv), &mode, Some(&cwd));
        return Ok(());
    }
    launch::spawn_detached(&argv, Some(&cwd))
}

// ----- run -----

fn run_main(args: Vec<String>) -> i32 {
    let cli = RunCli::parse_from(args);
    match run_inner(cli) {
        Ok(code) => code,
        Err(e) => report("run", &e),
    }
}

fn run_inner(cli: RunCli) -> Result<i32> {
    if let Some(code) = manage(Mode::Run, &cli.common, !cli.target.is_empty())? {
        return Ok(code);
    }
    let cfg = config::load()?;
    let req = Request {
        mode: Mode::Run,
        app: cli.common.app.as_deref(),
        cfg: &cfg,
    };
    if cli.target.is_empty() {
        if let Some(app) = req.app {
            let launch = resolve::app_only(app)?;
            return run_launch(cli.common.dry_run, &format!("app {app}"), &launch);
        }
        return Err(Error::usage(
            "nothing to run.\nUsage: run <program|file|folder> [args...]   (see run --help)",
        ));
    }
    let r = resolve_or_pick(&req, &cli.target[0], &cli.target[1..], !cli.common.dry_run)?;
    match r.action {
        Action::Launch(l) => run_launch(cli.common.dry_run, &r.kind, &l),
        Action::Subshell { dir, args } => {
            let (argv, mode, rule) = if args.is_empty() {
                let shell = std::env::var("SHELL")
                    .ok()
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "sh".into());
                (
                    vec![shell],
                    "subshell (type exit to return)",
                    "built-in: folder",
                )
            } else {
                (
                    args,
                    "foreground, inside the folder",
                    "built-in: folder with command",
                )
            };
            if cli.common.dry_run {
                print_plan(&r.kind, rule, &argv, None, mode, Some(&dir));
                return Ok(0);
            }
            std::env::set_current_dir(&dir)
                .map_err(|e| Error::new(format!("cannot enter {}: {e}", dir.display())))?;
            if argv.len() == 1 && rule == "built-in: folder" {
                eprintln!("run: new shell in {} (type exit to return)", dir.display());
            }
            Err(launch::exec(&argv, None))
        }
    }
}

fn run_launch(dry_run: bool, kind: &str, l: &Launch) -> Result<i32> {
    if dry_run {
        print_plan(
            kind,
            &l.rule,
            &l.argv,
            None,
            "foreground (this terminal)",
            l.cwd.as_deref(),
        );
        return Ok(0);
    }
    Err(launch::exec(&l.argv, l.cwd.as_deref()))
}
