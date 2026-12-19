//! Starting programs: detached (open), in the foreground (run), in a terminal, or revealing a file.

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use crate::err;
use crate::util::{self, Error, Result};

/// How long `open` watches a new process for an immediate failure.
const CHECK: Duration = Duration::from_millis(300);

fn spawn_error(prog: &str, e: std::io::Error) -> Error {
    if e.kind() == std::io::ErrorKind::NotFound {
        Error {
            msg: format!("command not found: {prog}"),
            code: 127,
        }
    } else {
        err!("cannot start {prog}: {e}")
    }
}

fn describe(st: ExitStatus) -> String {
    match (st.code(), st.signal()) {
        (Some(c), _) => format!("status {c}"),
        (_, Some(s)) => format!("signal {s}"),
        _ => "an error".into(),
    }
}

/// Starts a program in its own session with no terminal output, and returns.
/// If it fails within a moment, that is reported.
pub fn spawn_detached(argv: &[String], cwd: Option<&Path>) -> Result<()> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    // SAFETY: setsid is async-signal-safe and only detaches the child from our terminal.
    unsafe {
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let mut child = cmd.spawn().map_err(|e| spawn_error(&argv[0], e))?;
    let start = Instant::now();
    while start.elapsed() < CHECK {
        if let Some(st) = child.try_wait()? {
            if st.success() {
                return Ok(());
            }
            return Err(err!(
                "{} exited with {} right after starting (use `run` to see its output)",
                argv[0],
                describe(st)
            ));
        }
        sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// Replaces this process with the program (keeps the terminal, signals and exit code).
pub fn exec(argv: &[String], cwd: Option<&Path>) -> Error {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..]);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    spawn_error(&argv[0], cmd.exec())
}

/// Shows a file selected in the file manager (org.freedesktop.FileManager1).
pub fn reveal(path: &Path) -> Result<()> {
    let uri = util::path_to_uri(&util::absolute(path));
    let gdbus = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--timeout",
            "5",
            "--dest",
            "org.freedesktop.FileManager1",
            "--object-path",
            "/org/freedesktop/FileManager1",
            "--method",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("['{}']", uri.replace('\'', "%27")),
            "",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if gdbus.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    let dbus_send = Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--reply-timeout=5000",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
            &format!("array:string:{uri}"),
            "string:",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if dbus_send.is_ok_and(|s| s.success()) {
        return Ok(());
    }
    Err(err!("the file manager does not support revealing files"))
}
