//! End-to-end tests. Each test gets a fake system: a fake `xdg-mime`, desktop entries,
//! dummy programs and its own config, so nothing real is started.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use std::io::Write;

const XDG_MIME: &str = r#"#!/bin/sh
if [ "$1" = query ] && [ "$2" = filetype ]; then
  case "$3" in
    *.txt|*.rs) echo text/plain ;;
    *.png) echo image/png ;;
    *.exe) echo application/x-ms-dos-executable ;;
    *.sh) echo application/x-shellscript ;;
    *.py) echo text/x-python ;;
    *) echo application/octet-stream ;;
  esac
elif [ "$1" = query ] && [ "$2" = default ]; then
  case "$3" in
    text/plain|text/x-python|application/x-shellscript) echo editor.desktop ;;
    image/png) echo viewer.desktop ;;
    inode/directory) echo files.desktop ;;
    x-scheme-handler/https|x-scheme-handler/http) echo browser.desktop ;;
  esac
fi
"#;

struct Env {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    bin: PathBuf,
    work: PathBuf,
}

fn write_exec(p: &Path, body: &str) {
    fs::write(p, body).unwrap();
    fs::set_permissions(p, fs::Permissions::from_mode(0o755)).unwrap();
}

impl Env {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        let bin = root.join("bin");
        let apps = root.join("share/applications");
        let work = root.join("work");
        for d in [
            &bin,
            &apps,
            &work,
            &root.join("empty"),
            &root.join("config"),
        ] {
            fs::create_dir_all(d).unwrap();
        }
        write_exec(&bin.join("xdg-mime"), XDG_MIME);
        for prog in [
            "code", "loupe", "nautilus", "firefox", "wine", "htop", "kitty", "foot",
        ] {
            write_exec(&bin.join(prog), "#!/bin/sh\nexit 0\n");
        }
        write_exec(&bin.join("failing"), "#!/bin/sh\nexit 3\n");
        let exe = env!("CARGO_BIN_EXE_openrun");
        for name in ["open", "run", "openrun"] {
            symlink(exe, bin.join(name)).unwrap();
        }
        let entries = [
            ("editor.desktop", "Editor", "code %F", false),
            ("viewer.desktop", "Viewer", "loupe %U", false),
            ("files.desktop", "Files", "nautilus %U", false),
            ("browser.desktop", "Browser", "firefox %u", false),
            ("htop.desktop", "Htop", "htop", true),
        ];
        for (id, name, exec, terminal) in entries {
            fs::write(
                apps.join(id),
                format!("[Desktop Entry]\nType=Application\nName={name}\nExec={exec}\nTerminal={terminal}\n"),
            )
            .unwrap();
        }
        fs::write(work.join("notes.txt"), "hello").unwrap();
        fs::write(work.join("main.rs"), "fn main() {}").unwrap();
        fs::write(work.join("setup.exe"), "MZ").unwrap();
        fs::create_dir(work.join("sub")).unwrap();
        Env {
            _tmp: tmp,
            root,
            bin,
            work,
        }
    }

    fn config_path(&self) -> PathBuf {
        self.root.join("config/openrun/config.toml")
    }

    fn config(&self, text: &str) {
        fs::create_dir_all(self.config_path().parent().unwrap()).unwrap();
        fs::write(self.config_path(), text).unwrap();
    }

    fn cmd(&self, name: &str) -> Command {
        let mut c = Command::new(self.bin.join(name));
        c.current_dir(&self.work)
            .env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("HOME", &self.root)
            .env("XDG_DATA_HOME", self.root.join("share"))
            .env("XDG_DATA_DIRS", self.root.join("empty"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("OPENRUN_TERMINAL", "kitty")
            .env("SHELL", "/bin/sh")
            .stdin(Stdio::null());
        c
    }

    fn run(&self, name: &str, args: &[&str]) -> Output {
        self.cmd(name).args(args).output().unwrap()
    }

    fn stdout(&self, name: &str, args: &[&str]) -> String {
        let out = self.run(name, args);
        assert!(
            out.status.success(),
            "{name} {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn work(&self, rel: &str) -> String {
        self.work.join(rel).to_string_lossy().into_owned()
    }
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn open_file_uses_xdg_default() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "notes.txt"]);
    assert!(
        out.contains(&format!("program: code {}", env.work("notes.txt"))),
        "{out}"
    );
    assert!(
        out.contains("xdg default for text/plain (editor.desktop)"),
        "{out}"
    );
    assert!(out.contains("mode:    background"), "{out}");
}

#[test]
fn config_rules_win_over_xdg() {
    let env = Env::new();
    env.config("[open.ext]\ntxt = \"loupe --view\"\nexe = \"wine\"\n[open.mime]\n\"text/*\" = \"firefox\"\n");
    let out = env.stdout("open", &["-n", "notes.txt"]);
    assert!(
        out.contains(&format!("program: loupe --view {}", env.work("notes.txt"))),
        "{out}"
    );
    assert!(out.contains("config [open.ext] txt"), "{out}");
    let out = env.stdout("open", &["-n", "setup.exe", "/quiet"]);
    assert!(
        out.contains(&format!("program: wine {} /quiet", env.work("setup.exe"))),
        "{out}"
    );
    let out = env.stdout("open", &["-n", "main.rs"]);
    assert!(out.contains("config [open.mime] text/*"), "{out}");
}

#[test]
fn no_args_opens_current_folder() {
    let env = Env::new();
    let out = env.stdout("open", &["-n"]);
    assert!(
        out.contains(&format!("program: nautilus {}", env.work.display())),
        "{out}"
    );
}

#[test]
fn urls_and_aliases() {
    let env = Env::new();
    env.config("[alias]\nyt = \"https://www.youtube.com/results?search_query={}\"\ngh = \"https://github.com/{raw}\"\n");
    let out = env.stdout("open", &["-n", "https://example.org/a?b=c"]);
    assert!(
        out.contains("program: firefox 'https://example.org/a?b=c'"),
        "{out}"
    );
    let out = env.stdout("open", &["-n", "yt:", "lofi", "hip hop & chill"]);
    assert!(
        out.contains("search_query=lofi%20hip%20hop%20%26%20chill"),
        "{out}"
    );
    let out = env.stdout("open", &["-n", "gh:eppic/openrun"]);
    assert!(out.contains("https://github.com/eppic/openrun"), "{out}");
}

#[test]
fn file_line_jumps_in_known_editor() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "main.rs:42"]);
    assert!(
        out.contains(&format!("program: code -g {}:42:1", env.work("main.rs"))),
        "{out}"
    );
    let out = env.stdout("open", &["-n", "main.rs:42:7"]);
    assert!(out.contains(":42:7"), "{out}");
}

#[test]
fn programs_and_arguments() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "loupe", "--flag", "x y"]);
    assert!(out.contains("program: loupe --flag 'x y'"), "{out}");
    let out = env.stdout("open", &["-n", "loupe --a 'b c'"]);
    assert!(out.contains("program: loupe --a 'b c'"), "{out}");
    let out = env.stdout("open", &["-n", "notes.txt", "extra.pdf"]);
    assert!(
        out.contains(&format!(
            "program: code {} extra.pdf",
            env.work("notes.txt")
        )),
        "{out}"
    );
}

#[test]
fn terminal_programs_get_a_window_or_tab() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "htop"]);
    assert!(out.contains("mode:    new window of kitty"), "{out}");
    assert!(out.contains("command: kitty --directory"), "{out}");
    let out = env.stdout("open", &["-n", "-t", "htop"]);
    assert!(
        out.contains("command: kitty @ launch '--type=tab'"),
        "{out}"
    );
    assert!(out.contains("experimental"), "{out}");
    let out = env
        .cmd("open")
        .env("OPENRUN_TERMINAL", "foot")
        .args(["-n", "-t", "loupe"])
        .output()
        .unwrap();
    assert!(
        stderr(&out).contains("foot can't open tabs; opening a window"),
        "{}",
        stderr(&out)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("command: foot"));
}

#[test]
fn multi_and_stdin() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "-m", "loupe --a", "notes.txt"]);
    assert!(out.contains("program: loupe --a"), "{out}");
    assert!(out.contains("program: code"), "{out}");

    let mut child = env
        .cmd("open")
        .args(["-n", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"notes.txt\nmain.rs\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let out = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.matches("program: code").count(), 2, "{out}");
}

#[test]
fn app_flag_overrides() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "-a", "loupe", "notes.txt"]);
    assert!(
        out.contains(&format!("program: loupe {}", env.work("notes.txt"))),
        "{out}"
    );
    let out = env.stdout("open", &["-n", "-a", "Viewer", "notes.txt"]);
    assert!(out.contains("viewer.desktop"), "{out}");
}

#[test]
fn reveal_dry_run() {
    let env = Env::new();
    let out = env.stdout("open", &["-n", "-r", "notes.txt"]);
    assert!(out.contains("reveal in file manager"), "{out}");
}

#[test]
fn open_reports_programs_that_fail_at_once() {
    let env = Env::new();
    let out = env.run("open", &["failing"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("exited with status 3"),
        "{}",
        stderr(&out)
    );
    let out = env.run("open", &["loupe"]);
    assert!(out.status.success(), "{}", stderr(&out));
}

#[test]
fn not_found_suggests() {
    let env = Env::new();
    let out = env.run("open", &["notes.tx"]);
    assert_eq!(out.status.code(), Some(127));
    let err = stderr(&out);
    assert!(
        err.contains("not found: notes.tx")
            && err.contains("did you mean:")
            && err.contains("notes.txt"),
        "{err}"
    );
    env.config("[settings]\nfuzzy = false\n");
    let out = env.run("open", &["notes.tx"]);
    assert!(!stderr(&out).contains("did you mean"));
}

#[test]
fn run_scripts_and_programs() {
    let env = Env::new();
    write_exec(
        &env.work.join("script.sh"),
        "#!/bin/sh\necho \"args: $*\"\nexit 3\n",
    );
    fs::write(
        env.work.join("tool.py"),
        "#!/usr/bin/env python3\nprint(1)\n",
    )
    .unwrap();
    fs::write(env.work.join("plain.sh"), "echo plain $1\n").unwrap();

    let out = env.stdout("run", &["-n", "script.sh", "a", "b"]);
    assert!(out.contains("program: ./script.sh a b"), "{out}");
    let out = env.stdout("run", &["-n", "tool.py"]);
    assert!(
        out.contains("program: /usr/bin/env python3 ./tool.py"),
        "{out}"
    );

    let out = env.run("run", &["script.sh", "x y"]);
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "args: x y\n");
    let out = env.run("run", &["plain.sh", "ok"]);
    assert_eq!(String::from_utf8_lossy(&out.stdout), "plain ok\n");
}

#[test]
fn run_uses_run_rules_then_open_rules() {
    let env = Env::new();
    env.config("[open.ext]\nexe = \"wine\"\n[run.ext]\npy = \"python3\"\n");
    fs::write(env.work.join("x.py"), "print(1)\n").unwrap();
    let out = env.stdout("run", &["-n", "x.py"]);
    assert!(
        out.contains(&format!("program: python3 {}", env.work("x.py"))),
        "{out}"
    );
    let out = env.stdout("run", &["-n", "setup.exe"]);
    assert!(out.contains("program: wine"), "{out}");
    assert!(out.contains("foreground"), "{out}");
}

#[test]
fn run_folders() {
    let env = Env::new();
    let out = env.stdout("run", &["-n", "sub"]);
    assert!(out.contains("subshell"), "{out}");
    let out = env.stdout("run", &["sub", "pwd"]);
    assert!(out.trim().ends_with("/work/sub"), "{out}");
}

#[test]
fn run_without_target_warns() {
    let env = Env::new();
    let out = env.run("run", &[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(stderr(&out).contains("nothing to run"));
}

#[test]
fn default_and_unset_edit_the_config_sorted() {
    let env = Env::new();
    env.config("# my notes\n[alias]\ngh = \"https://github.com/{raw}\"\n");
    for args in [
        vec!["-d", "https:", "firefox"],
        vec!["-d", ".exe", "wine"],
        vec!["-d", "image/*", "loupe"],
        vec!["-d", ".bat", "wine"],
    ] {
        env.stdout("open", &args);
    }
    env.stdout("run", &["-d", ".py", "python3"]);
    let text = fs::read_to_string(env.config_path()).unwrap();
    let pos = |s: &str| {
        text.find(s)
            .unwrap_or_else(|| panic!("{s} missing in:\n{text}"))
    };
    assert!(pos("[open.ext]") < pos("[open.mime]"), "{text}");
    assert!(pos("[open.mime]") < pos("[open.scheme]"), "{text}");
    assert!(pos("[open.scheme]") < pos("[run.ext]"), "{text}");
    assert!(pos("[run.ext]") < pos("[alias]"), "{text}");
    assert!(pos("bat = ") < pos("exe = "), "{text}");
    assert!(text.contains("# my notes"), "{text}");
    assert!(text.contains("\"image/*\" = \"loupe\""), "{text}");

    env.stdout("open", &["-u", ".exe"]);
    let text = fs::read_to_string(env.config_path()).unwrap();
    assert!(!text.contains("exe ="), "{text}");
    assert_eq!(env.run("open", &["-u", ".exe"]).status.code(), Some(1));
    assert_eq!(
        env.run("open", &["-d", "exe", "wine"]).status.code(),
        Some(2)
    );

    let list = env.stdout("open", &["-l"]);
    assert!(
        list.contains(".bat") && list.contains("python3") && list.contains("terminal: kitty"),
        "{list}"
    );
}

#[test]
fn default_creates_config_with_header() {
    let env = Env::new();
    env.stdout("open", &["-d", ".exe", "wine"]);
    let text = fs::read_to_string(env.config_path()).unwrap();
    assert!(text.starts_with("# openrun configuration"), "{text}");
    assert!(text.contains("[open.ext]\nexe = \"wine\""), "{text}");
}

#[test]
fn init_writes_example_once() {
    let env = Env::new();
    env.stdout("openrun", &["init"]);
    assert!(
        fs::read_to_string(env.config_path())
            .unwrap()
            .contains("[alias]")
    );
    let again = env.run("openrun", &["init"]);
    assert_eq!(again.status.code(), Some(1));
    assert!(stderr(&again).contains("--force"));
    env.stdout("openrun", &["init", "--force"]);
    assert!(env.config_path().with_extension("toml.bak").exists());
    env.config("   \n");
    env.stdout("openrun", &["init"]);
}

#[test]
fn completion_helper() {
    let env = Env::new();
    env.config("[alias]\ngh = \"https://github.com/{raw}\"\n");
    let out = env.stdout("openrun", &["__complete", "--", "open", "g"]);
    assert!(out.contains("gh:\thttps://github.com/{raw}"), "{out}");
    assert!(out.trim_end().ends_with("@files"), "{out}");
    let out = env.stdout("openrun", &["__complete", "--", "open", "-a", "lou"]);
    assert!(out.contains("loupe\tViewer"), "{out}");
    let out = env.stdout("openrun", &["__complete", "--", "run", "htop", ""]);
    assert_eq!(out.trim(), "@delegate 1");
    let out = env.stdout("openrun", &["completions", "fish"]);
    assert!(out.contains("__openrun_complete"));
}

#[test]
fn openrun_subcommands_dispatch() {
    let env = Env::new();
    let out = env.stdout("openrun", &["open", "-n", "notes.txt"]);
    assert!(out.contains("program: code"), "{out}");
    let out = env.stdout("openrun", &["run", "-n", "loupe"]);
    assert!(out.contains("foreground"), "{out}");
}
