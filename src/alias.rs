//! Aliases: `name:query` shortcuts defined in `[alias]`.

use std::collections::BTreeMap;

use crate::util::{self, Result};

#[derive(Debug, PartialEq)]
pub enum Expanded {
    Url(String),
    Command(Vec<String>),
}

/// Splits `name:query` if `name` is a defined alias.
pub fn split<'a>(
    target: &'a str,
    aliases: &'a BTreeMap<String, String>,
) -> Option<(&'a str, &'a str, &'a str)> {
    let (name, query) = target.split_once(':')?;
    let template = aliases.get(name)?;
    Some((name, query, template.as_str()))
}

/// True if a string starts like a URL (`scheme://` or `mailto:` style).
pub fn is_url_template(t: &str) -> bool {
    let Some((scheme, rest)) = t.split_once(':') else {
        return false;
    };
    let valid = scheme
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    valid
        && (rest.starts_with("//") || matches!(scheme, "mailto" | "tel" | "sms" | "magnet" | "geo"))
}

/// Fills an alias template. In URLs `{}` is percent-encoded and `{raw}` is not.
/// Other templates are commands; the query becomes one argument, no shell is involved.
pub fn expand(template: &str, query: &str) -> Result<Expanded> {
    if is_url_template(template) {
        let enc = util::url_encode(query);
        let url = util::fill_placeholders(template, &[("{raw}", query), ("{}", &enc)]);
        return Ok(Expanded::Url(url));
    }
    let words = util::split_command(template)?;
    let mut used = false;
    let mut argv: Vec<String> = words
        .iter()
        .map(|w| {
            if w.contains("{}") || w.contains("{raw}") {
                used = true;
            }
            util::fill_placeholders(w, &[("{raw}", query), ("{}", query)])
        })
        .collect();
    if !used && !query.is_empty() {
        argv.push(query.to_string());
    }
    Ok(Expanded::Command(argv))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn url_alias_encodes() {
        assert_eq!(
            expand("https://www.youtube.com/results?search_query={}", "lofi hip hop & chill #1").unwrap(),
            Expanded::Url("https://www.youtube.com/results?search_query=lofi%20hip%20hop%20%26%20chill%20%231".into())
        );
        assert_eq!(
            expand("https://github.com/{raw}", "eppic/openrun").unwrap(),
            Expanded::Url("https://github.com/eppic/openrun".into())
        );
    }

    #[test]
    fn command_alias_keeps_one_argument() {
        assert_eq!(
            expand("@terminal man {}", "git commit; rm -rf x").unwrap(),
            Expanded::Command(vec![
                "@terminal".into(),
                "man".into(),
                "git commit; rm -rf x".into()
            ])
        );
        assert_eq!(
            expand("echo", "a b").unwrap(),
            Expanded::Command(vec!["echo".into(), "a b".into()])
        );
    }

    #[test]
    fn split_only_known_aliases() {
        let mut a = BTreeMap::new();
        a.insert("gh".to_string(), "https://github.com/{}".to_string());
        assert_eq!(split("gh:x/y", &a).map(|s| s.1), Some("x/y"));
        assert!(split("main.rs:42", &a).is_none());
    }
}
