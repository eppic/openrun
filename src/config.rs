//! Reading and editing `~/.config/openrun/config.toml`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use toml_edit::{DocumentMut, Item, Table, value};

use crate::err;
use crate::util::Result;

/// The example config written by `openrun init`.
pub const EXAMPLE: &str = include_str!("../config.example.toml");

const NEW_FILE_HEADER: &str =
    "# openrun configuration. See `openrun init` for a commented example.\n";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Open,
    Run,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Open => "open",
            Mode::Run => "run",
        }
    }
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct Config {
    pub settings: Settings,
    pub open: Rules,
    pub run: Rules,
    pub alias: BTreeMap<String, String>,
    pub terminals: BTreeMap<String, TerminalConfig>,
    pub editors: BTreeMap<String, EditorConfig>,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(default)]
pub struct Settings {
    /// Terminal used when openrun does not run inside a known terminal.
    pub terminal: Option<String>,
    /// Use fzf (or suggestions) when a target is not found.
    pub fuzzy: bool,
    /// Keep terminal windows open after the program ends.
    pub hold: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            terminal: None,
            fuzzy: true,
            hold: true,
        }
    }
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct Rules {
    pub ext: BTreeMap<String, String>,
    pub mime: BTreeMap<String, String>,
    pub scheme: BTreeMap<String, String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct TerminalConfig {
    pub window: Option<Vec<String>>,
    pub tab: Option<Vec<String>>,
    pub detect: Vec<String>,
}

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default)]
pub struct EditorConfig {
    pub line: Vec<String>,
}

impl Config {
    pub fn rules(&self, mode: Mode) -> &Rules {
        match mode {
            Mode::Open => &self.open,
            Mode::Run => &self.run,
        }
    }

    fn normalize(mut self) -> Self {
        for rules in [&mut self.open, &mut self.run] {
            rules.ext = std::mem::take(&mut rules.ext)
                .into_iter()
                .map(|(k, v)| {
                    (
                        k.trim_start_matches("*.")
                            .trim_start_matches('.')
                            .to_lowercase(),
                        v,
                    )
                })
                .collect();
            rules.scheme = std::mem::take(&mut rules.scheme)
                .into_iter()
                .map(|(k, v)| (k.trim_end_matches(':').to_lowercase(), v))
                .collect();
            rules.mime = std::mem::take(&mut rules.mime)
                .into_iter()
                .map(|(k, v)| (k.to_lowercase(), v))
                .collect();
        }
        self
    }
}

impl Rules {
    /// Finds a rule for a mime type: exact match first, then `type/*`.
    pub fn for_mime(&self, mime: &str) -> Option<(&str, &str)> {
        let mime = mime.to_lowercase();
        if let Some((k, v)) = self.mime.get_key_value(&mime) {
            return Some((k, v));
        }
        let major = mime.split('/').next()?;
        let wildcard = format!("{major}/*");
        self.mime
            .get_key_value(&wildcard)
            .map(|(k, v)| (k.as_str(), v.as_str()))
    }
}

pub fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("OPENRUN_CONFIG") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::util::home().join(".config"));
    base.join("openrun").join("config.toml")
}

pub fn load() -> Result<Config> {
    let p = path();
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(err!("cannot read {}: {e}", p.display())),
    };
    let cfg: Config =
        toml::from_str(&text).map_err(|e| err!("invalid config {}:\n{e}", p.display()))?;
    Ok(cfg.normalize())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RuleKind {
    Ext,
    Mime,
    Scheme,
}

impl RuleKind {
    pub fn table(self) -> &'static str {
        match self {
            RuleKind::Ext => "ext",
            RuleKind::Mime => "mime",
            RuleKind::Scheme => "scheme",
        }
    }
}

/// Parses a rule type given on the command line: `.ext`, `type/subtype` or `scheme:`.
pub fn parse_type(s: &str) -> Result<(RuleKind, String)> {
    let s = s.trim();
    if let Some(ext) = s.strip_prefix("*.").or_else(|| s.strip_prefix('.')) {
        if !ext.is_empty() && !ext.contains('/') {
            return Ok((RuleKind::Ext, ext.to_lowercase()));
        }
    } else if s.contains('/') && !s.starts_with('/') && !s.ends_with('/') {
        return Ok((RuleKind::Mime, s.to_lowercase()));
    } else if let Some(scheme) = s.strip_suffix(':') {
        let valid = scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
        if valid {
            return Ok((RuleKind::Scheme, scheme.to_lowercase()));
        }
    }
    Err(crate::util::Error::usage(format!(
        "unknown type '{s}': use an extension (.exe), a mime type (image/png, image/*) or a URL scheme (https:)"
    )))
}

/// Shows a rule key the way it is typed on the command line.
pub fn display_key(kind: RuleKind, key: &str) -> String {
    match kind {
        RuleKind::Ext => format!(".{key}"),
        RuleKind::Mime => key.to_string(),
        RuleKind::Scheme => format!("{key}:"),
    }
}

struct ConfigDoc {
    path: PathBuf,
    doc: DocumentMut,
    /// The file did not exist or was empty: a header comment is added on write.
    new: bool,
}

fn read_doc() -> Result<ConfigDoc> {
    let p = path();
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(err!("cannot read {}: {e}", p.display())),
    };
    let new = text.trim().is_empty();
    let doc = text
        .parse::<DocumentMut>()
        .map_err(|e| err!("invalid config {}:\n{e}", p.display()))?;
    Ok(ConfigDoc { path: p, doc, new })
}

fn write_doc(cd: &mut ConfigDoc) -> Result<()> {
    sort_document(&mut cd.doc);
    if let Some(dir) = cd.path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut text = cd.doc.to_string();
    if cd.new {
        text = format!("{NEW_FILE_HEADER}\n{}", text.trim_start());
    }
    fs::write(&cd.path, text).map_err(|e| err!("cannot write {}: {e}", cd.path.display()))
}

fn rule_table(doc: &mut DocumentMut, mode: Mode, kind: RuleKind) -> Result<&mut Table> {
    let parent = doc
        .entry(mode.name())
        .or_insert_with(|| {
            let mut t = Table::new();
            t.set_implicit(true);
            Item::Table(t)
        })
        .as_table_mut()
        .ok_or_else(|| err!("config: [{}] is not a table", mode.name()))?;
    parent
        .entry(kind.table())
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_mut()
        .ok_or_else(|| err!("config: [{}.{}] is not a table", mode.name(), kind.table()))
}

/// Adds or replaces a rule. The file keeps its comments and gets sorted by type.
pub fn set_rule(mode: Mode, kind: RuleKind, key: &str, command: &str) -> Result<PathBuf> {
    let mut cd = read_doc()?;
    let table = rule_table(&mut cd.doc, mode, kind)?;
    table[key] = value(command);
    table.sort_values();
    write_doc(&mut cd)?;
    Ok(cd.path)
}

/// Removes a rule. Returns false if there was none.
pub fn unset_rule(mode: Mode, kind: RuleKind, key: &str) -> Result<bool> {
    let p = path();
    if !p.exists() {
        return Ok(false);
    }
    let mut cd = read_doc()?;
    let removed = cd
        .doc
        .get_mut(mode.name())
        .and_then(|t| t.get_mut(kind.table()))
        .and_then(|t| t.as_table_mut())
        .map(|t| t.remove(key).is_some())
        .unwrap_or(false);
    if removed {
        write_doc(&mut cd)?;
    }
    Ok(removed)
}

fn section_rank(path: &str) -> isize {
    const ORDER: [&str; 8] = [
        "settings",
        "open.ext",
        "open.mime",
        "open.scheme",
        "run.ext",
        "run.mime",
        "run.scheme",
        "alias",
    ];
    if let Some(i) = ORDER.iter().position(|&s| s == path) {
        return i as isize;
    }
    if path.starts_with("terminals.") {
        return 8;
    }
    if path.starts_with("editors.") {
        return 9;
    }
    10
}

/// Orders tables: settings, open.*, run.*, alias, terminals, editors, everything else.
fn sort_document(doc: &mut DocumentMut) {
    fn visit(table: &mut Table, prefix: &str, counter: &mut isize) {
        for (key, item) in table.iter_mut() {
            let Some(t) = item.as_table_mut() else {
                continue;
            };
            let path = if prefix.is_empty() {
                key.to_string()
            } else {
                format!("{prefix}.{key}")
            };
            *counter += 1;
            t.set_position(Some(section_rank(&path) * 100_000 + *counter));
            visit(t, &path, counter);
        }
    }
    let mut counter = 0;
    visit(doc.as_table_mut(), "", &mut counter);
}

/// Writes the example config if there is no config yet (or it is empty).
pub fn init(force: bool) -> Result<String> {
    let p = path();
    let existing = fs::read_to_string(&p).ok();
    let has_content = existing.as_deref().is_some_and(|t| !t.trim().is_empty());
    if has_content && !force {
        return Err(err!(
            "{} already exists and is not empty; nothing written.\nUse `openrun init --force` to replace it (a backup is kept).",
            p.display()
        ));
    }
    if let Some(dir) = p.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut msg = String::new();
    if has_content {
        let backup = p.with_extension("toml.bak");
        fs::copy(&p, &backup)?;
        msg.push_str(&format!("backup: {}\n", backup.display()));
    }
    fs::write(&p, EXAMPLE)?;
    msg.push_str(&format!("wrote example config to {}", p.display()));
    Ok(msg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_types() {
        assert_eq!(parse_type(".EXE").unwrap(), (RuleKind::Ext, "exe".into()));
        assert_eq!(
            parse_type("*.tar.gz").unwrap(),
            (RuleKind::Ext, "tar.gz".into())
        );
        assert_eq!(
            parse_type("image/*").unwrap(),
            (RuleKind::Mime, "image/*".into())
        );
        assert_eq!(
            parse_type("https:").unwrap(),
            (RuleKind::Scheme, "https".into())
        );
        assert!(parse_type("exe").is_err());
        assert!(parse_type("/abs").is_err());
        assert!(parse_type(".").is_err());
    }

    #[test]
    fn example_config_parses() {
        let cfg: Config = toml::from_str(EXAMPLE).unwrap();
        assert!(cfg.settings.fuzzy);
        assert!(cfg.alias.contains_key("gh"));
    }

    #[test]
    fn mime_wildcards() {
        let mut r = Rules::default();
        r.mime.insert("image/*".into(), "loupe".into());
        r.mime.insert("image/png".into(), "gimp".into());
        assert_eq!(r.for_mime("image/png").unwrap().1, "gimp");
        assert_eq!(r.for_mime("image/jpeg").unwrap().1, "loupe");
        assert!(r.for_mime("text/plain").is_none());
    }

    #[test]
    fn sorting_orders_sections_and_keeps_comments() {
        let mut doc = "# top\n[alias]\nb = \"2\"\n\n# exe comment\n[open.scheme]\nhttps = \"firefox\"\n\n[open.ext]\nz = \"1\"\na = \"2\"\n"
            .parse::<DocumentMut>()
            .unwrap();
        doc["open"]["ext"].as_table_mut().unwrap().sort_values();
        sort_document(&mut doc);
        let out = doc.to_string();
        let ext = out.find("[open.ext]").unwrap();
        let scheme = out.find("[open.scheme]").unwrap();
        let alias = out.find("[alias]").unwrap();
        assert!(ext < scheme && scheme < alias, "{out}");
        assert!(out.contains("# exe comment\n[open.scheme]"), "{out}");
        assert!(out.find("a = \"2\"").unwrap() < out.find("z = \"1\"").unwrap());
    }
}
