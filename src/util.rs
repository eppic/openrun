//! Small helpers shared by all modules.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};

/// Error with a message and a process exit code.
#[derive(Debug)]
pub struct Error {
    pub msg: String,
    pub code: i32,
}

impl Error {
    pub fn new(msg: impl Into<String>) -> Self {
        Error {
            msg: msg.into(),
            code: 1,
        }
    }

    pub fn usage(msg: impl Into<String>) -> Self {
        Error {
            msg: msg.into(),
            code: 2,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.msg)
    }
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::new(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[macro_export]
macro_rules! err {
    ($($t:tt)*) => { $crate::util::Error::new(format!($($t)*)) };
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Expands a leading `~` or `~/` to the home directory.
pub fn expand_tilde(s: &str) -> String {
    if s == "~" {
        return home().to_string_lossy().into_owned();
    }
    match s.strip_prefix("~/") {
        Some(rest) => home().join(rest).to_string_lossy().into_owned(),
        None => s.to_string(),
    }
}

/// Expands `$VAR` and `${VAR}`. Unset variables become empty, like in a shell.
pub fn expand_env(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '{' {
                if let Some(end) = chars[i + 2..].iter().position(|&c| c == '}') {
                    let name: String = chars[i + 2..i + 2 + end].iter().collect();
                    out.push_str(&std::env::var(&name).unwrap_or_default());
                    i += end + 3;
                    continue;
                }
            } else if chars[i + 1] == '_' || chars[i + 1].is_ascii_alphabetic() {
                let mut j = i + 1;
                while j < chars.len() && (chars[j] == '_' || chars[j].is_ascii_alphanumeric()) {
                    j += 1;
                }
                let name: String = chars[i + 1..j].iter().collect();
                out.push_str(&std::env::var(&name).unwrap_or_default());
                i = j;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Splits a command line like a POSIX shell would (quotes, escapes), after expanding env vars.
pub fn split_command(s: &str) -> Result<Vec<String>> {
    let words = shlex::split(&expand_env(s)).ok_or_else(|| err!("cannot parse command: {s}"))?;
    if words.is_empty() {
        return Err(err!("empty command"));
    }
    Ok(words)
}

/// Joins arguments into a string that a shell would split back into the same arguments.
pub fn shell_join(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            shlex::try_quote(a)
                .map(|q| q.into_owned())
                .unwrap_or_else(|_| a.clone())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn is_executable(p: &Path) -> bool {
    fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Looks a program up in `$PATH`. Names containing `/` are checked directly.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    if name.contains('/') {
        let p = PathBuf::from(name);
        return is_executable(&p).then_some(p);
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| is_executable(p))
}

/// All program names in `$PATH`.
pub fn path_commands() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let Some(path) = std::env::var_os("PATH") else {
        return out;
    };
    for dir in std::env::split_paths(&path) {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            if is_executable(&entry.path())
                && let Some(name) = entry.file_name().to_str()
            {
                out.insert(name.to_string());
            }
        }
    }
    out
}

pub fn basename(s: &str) -> &str {
    s.rsplit('/').next().unwrap_or(s)
}

/// Possible extension keys of a file name, longest first: `a.tar.gz` gives `tar.gz`, `gz`.
pub fn ext_candidates(path: &Path) -> Vec<String> {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return vec![];
    };
    let name = name.trim_start_matches('.').to_lowercase();
    let mut out = Vec::new();
    for (i, c) in name.char_indices() {
        if c == '.' && i + 1 < name.len() {
            out.push(name[i + 1..].to_string());
        }
    }
    out
}

/// Makes a path absolute (relative to the current directory) without resolving symlinks.
pub fn absolute(p: &Path) -> PathBuf {
    let joined = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("/"))
            .join(p)
    };
    let mut out = PathBuf::new();
    for comp in joined.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// A path that can be executed directly: relative names get a `./` prefix.
pub fn exec_path(p: &str) -> String {
    if p.contains('/') {
        p.to_string()
    } else {
        format!("./{p}")
    }
}

/// Reads the first bytes of a file.
pub fn head(p: &Path, n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    match fs::File::open(p).and_then(|mut f| f.read(&mut buf)) {
        Ok(len) => {
            buf.truncate(len);
            buf
        }
        Err(_) => vec![],
    }
}

pub fn is_elf(p: &Path) -> bool {
    head(p, 4) == b"\x7fELF"
}

/// Parses a `#!` line the way Linux does: interpreter plus at most one argument.
pub fn shebang(p: &Path) -> Option<Vec<String>> {
    let bytes = head(p, 256);
    let rest = bytes.strip_prefix(b"#!")?;
    let line = rest.split(|&b| b == b'\n').next()?;
    let line = String::from_utf8_lossy(line);
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let mut parts = line.splitn(2, [' ', '\t']);
    let interp = parts.next()?.to_string();
    let mut out = vec![interp];
    if let Some(arg) = parts.next() {
        let arg = arg.trim();
        if !arg.is_empty() {
            out.push(arg.to_string());
        }
    }
    Some(out)
}

/// Percent-encodes everything except unreserved URL characters.
pub fn url_encode(s: &str) -> String {
    encode(s, |b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
}

/// Percent-encodes a file path for a `file://` URI (keeps `/`).
pub fn path_to_uri(p: &Path) -> String {
    let s = p.to_string_lossy();
    format!(
        "file://{}",
        encode(&s, |b| b.is_ascii_alphanumeric() || b"-._~/".contains(&b))
    )
}

fn encode(s: &str, keep: impl Fn(u8) -> bool) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if keep(b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Decodes `%XX` sequences.
pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Replaces placeholders in one pass, so replaced text is never scanned again.
pub fn fill_placeholders(s: &str, pairs: &[(&str, &str)]) -> String {
    let mut out = String::new();
    let mut rest = s;
    'outer: while !rest.is_empty() {
        for (key, val) in pairs {
            if let Some(after) = rest.strip_prefix(key) {
                out.push_str(val);
                rest = after;
                continue 'outer;
            }
        }
        let c = rest.chars().next().unwrap();
        out.push(c);
        rest = &rest[c.len_utf8()..];
    }
    out
}

pub fn isatty(fd: i32) -> bool {
    // SAFETY: isatty only inspects the file descriptor.
    unsafe { libc::isatty(fd) == 1 }
}

/// Levenshtein distance, used for "did you mean" suggestions.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ext_candidates_longest_first() {
        assert_eq!(
            ext_candidates(Path::new("a/b.TAR.gz")),
            vec!["tar.gz", "gz"]
        );
        assert_eq!(ext_candidates(Path::new(".bashrc")), Vec::<String>::new());
        assert_eq!(ext_candidates(Path::new("noext")), Vec::<String>::new());
        assert_eq!(ext_candidates(Path::new("x.exe")), vec!["exe"]);
    }

    #[test]
    fn env_expansion() {
        unsafe { std::env::set_var("OPENRUN_TEST_VAR", "vim -p") };
        assert_eq!(expand_env("$OPENRUN_TEST_VAR {}"), "vim -p {}");
        assert_eq!(expand_env("${OPENRUN_TEST_VAR}x"), "vim -px");
        assert_eq!(expand_env("cost $5"), "cost $5");
        assert_eq!(expand_env("$OPENRUN_UNSET_VAR_XYZ!"), "!");
    }

    #[test]
    fn url_encoding() {
        assert_eq!(
            url_encode("lofi hip hop & chill"),
            "lofi%20hip%20hop%20%26%20chill"
        );
        assert_eq!(url_encode("a/b?c#d"), "a%2Fb%3Fc%23d");
        assert_eq!(url_encode("über"), "%C3%BCber");
        assert_eq!(url_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(url_decode("100%"), "100%");
        assert_eq!(path_to_uri(Path::new("/tmp/a b")), "file:///tmp/a%20b");
    }

    #[test]
    fn absolute_paths() {
        assert_eq!(absolute(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
    }

    #[test]
    fn placeholders_single_pass() {
        assert_eq!(
            fill_placeholders("x{raw}y{}", &[("{raw}", "a{}"), ("{}", "b")]),
            "xa{}yb"
        );
    }

    #[test]
    fn distance() {
        assert_eq!(edit_distance("firefox", "fierfox"), 2);
        assert_eq!(edit_distance("", "ab"), 2);
    }

    #[test]
    fn shell_join_quotes() {
        assert_eq!(shell_join(&["a b".into(), "c".into()]), "'a b' c");
    }
}
