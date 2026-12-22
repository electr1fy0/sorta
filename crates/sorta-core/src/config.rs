//! Sorting rules, read from YAML or from the one-line-per-folder format v0.7.0 used.

use regex::Regex;
use serde::Deserialize;

use crate::names::{Pattern as NamePattern, Recipe};
use crate::{Error, Result};

/// The rules used until someone writes their own.
pub const DEFAULT: &str = include_str!("default_config.yaml");

#[derive(Debug, Clone)]
pub enum Pattern {
    /// Matches every file.
    CatchAll,
    /// Found anywhere in the name, ignoring case.
    Keyword(String),
    /// Found at the end of the name, ignoring case.
    Extension(String),
    /// Found in the name as written.
    Regex(Regex),
}

#[derive(Debug, Clone)]
pub struct Matcher {
    pub pattern: Pattern,
    pub negate: bool,
}

#[derive(Debug, Clone)]
pub struct Rule {
    pub folder: String,
    pub priority: i64,
    pub match_all: bool,
    pub matchers: Vec<Matcher>,
    /// How to name the files it moves. Rules use only `clean` and `pattern`.
    pub names: Recipe,
}

#[derive(Debug, Clone, Default)]
pub struct Config {
    pub rules: Vec<Rule>,
    pub ignore: Vec<String>,
    pub warnings: Vec<String>,
}

impl Matcher {
    fn new(pattern: Pattern) -> Self {
        Matcher { pattern, negate: false }
    }

    fn parse(text: &str) -> std::result::Result<Self, String> {
        let text = text.trim();
        let (negate, text) = match text.strip_prefix('!') {
            Some(rest) => (true, rest.trim()),
            None => (false, text),
        };
        let pattern = if let Some(rest) = text.strip_prefix("regex(") {
            let source = rest.strip_suffix(')').ok_or_else(|| format!("malformed regex matcher {text:?}"))?;
            Pattern::Regex(compile(source)?)
        } else if text == "*" {
            Pattern::CatchAll
        } else if text.starts_with('.') {
            Pattern::Extension(text.to_owned())
        } else {
            Pattern::Keyword(text.to_owned())
        };
        Ok(Matcher { pattern, negate })
    }

    /// The way it is written in a rules file, such as `.pdf`, `invoice` or `!regex(^IMG)`.
    pub fn text(&self) -> String {
        let text = match &self.pattern {
            Pattern::CatchAll => "*".to_owned(),
            Pattern::Keyword(text) | Pattern::Extension(text) => text.clone(),
            Pattern::Regex(regex) => format!("regex({regex})"),
        };
        if self.negate { format!("!{text}") } else { text }
    }

    fn matches(&self, filename: &str, lower: &str) -> bool {
        let hit = match &self.pattern {
            Pattern::CatchAll => true,
            Pattern::Keyword(word) => lower.contains(&word.to_lowercase()),
            Pattern::Extension(extension) => lower.ends_with(&extension.to_lowercase()),
            Pattern::Regex(regex) => regex.is_match(filename),
        };
        hit != self.negate
    }
}

fn compile(source: &str) -> std::result::Result<Regex, String> {
    Regex::new(source).map_err(|e| format!("invalid regex {source:?}: {e}"))
}

impl Rule {
    /// A rule for files whose name has any of these words.
    pub fn new(folder: &str, words: &[&str]) -> Result<Self> {
        let words = words.iter().map(|word| word.trim()).filter(|word| !word.is_empty());
        let matchers = words.map(Matcher::parse).collect::<std::result::Result<Vec<_>, _>>();
        let matchers = matchers.map_err(|e| Error::new("invalid_config", e))?;
        let folder = crate::sorta::rule_folder(folder.trim())?;
        if matchers.is_empty() {
            return Err(Error::new("invalid_config", format!("{folder} needs at least one word")));
        }
        Ok(Rule { folder, priority: 0, match_all: false, matchers, names: Recipe::default() })
    }

    fn matches(&self, filename: &str, lower: &str) -> bool {
        let mut matchers = self.matchers.iter();
        if self.match_all {
            matchers.all(|m| m.matches(filename, lower))
        } else {
            matchers.any(|m| m.matches(filename, lower))
        }
    }

    /// Only catches what no other rule wants.
    pub fn is_fallback(&self) -> bool {
        matches!(self.matchers.as_slice(), [Matcher { pattern: Pattern::CatchAll, negate: false }])
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self> {
        let config = if is_shorthand(text) { parse_shorthand(text) } else { parse_yaml(text)? };
        if config.rules.is_empty() {
            return Err(Error::new("invalid_config", "config must contain at least one rule"));
        }
        Ok(config)
    }

    /// Writes the rules as YAML. Comments and unknown fields from the original file are lost.
    pub fn to_yaml(&self) -> String {
        let list = |items: Vec<String>| items.iter().map(|item| scalar(item)).collect::<Vec<_>>().join(", ");
        let mut out = String::from("rules:\n");
        for rule in &self.rules {
            out += &format!("  - folder: {}\n", scalar(&rule.folder));
            if rule.is_fallback() {
                out += "    catch_all: true\n";
            } else {
                out += &format!("    keywords: [{}]\n", list(rule.matchers.iter().map(Matcher::text).collect()));
            }
            if rule.match_all {
                out += "    match: all\n";
            }
            if rule.names.clean {
                out += "    clean: true\n";
            }
            if let Some(pattern) = &rule.names.pattern {
                out += &format!("    rename: {}\n", scalar(pattern.as_str()));
            }
            if rule.priority != 0 {
                out += &format!("    priority: {}\n", rule.priority);
            }
            out.push('\n');
        }
        if self.ignore.is_empty() {
            out.pop();
        } else {
            out += "ignore:\n";
            for pattern in &self.ignore {
                out += &format!("  - {}\n", scalar(pattern));
            }
        }
        out
    }

    /// The folder for a file, or `None` if no rule wants it.
    ///
    /// The highest priority wins. Between equals a specific rule beats a catch-all, and then the
    /// later rule wins.
    pub fn categorize(&self, filename: &str) -> Option<&str> {
        self.rule_for(filename).map(|rule| rule.folder.as_str())
    }

    /// The rule that wants a file.
    pub fn rule_for(&self, filename: &str) -> Option<&Rule> {
        let lower = filename.to_lowercase();
        self.rules
            .iter()
            // The Go version ignores rules with a negative priority, so existing files may rely on it.
            .filter(|rule| rule.priority >= 0 && rule.matches(filename, &lower))
            .max_by_key(|rule| (rule.priority, !rule.is_fallback()))
            .filter(|rule| !rule.folder.is_empty())
    }
}

/// Quotes text that YAML would read as something else.
fn scalar(text: &str) -> String {
    const WORDS: [&str; 11] = ["true", "false", "null", "yes", "no", "on", "off", "y", "n", ".inf", ".nan"];
    let plain = text.starts_with(|c: char| c.is_alphabetic() || c == '.')
        && text.chars().all(|c| c.is_alphanumeric() || " ._-/".contains(c))
        && !text.ends_with(' ')
        && !text.chars().nth(1).is_some_and(|c| c.is_ascii_digit() || c == '.')
        && !WORDS.contains(&text.to_lowercase().as_str());
    if plain { text.to_owned() } else { serde_json::Value::from(text).to_string() }
}

/// Whether rewriting this text from the parsed rules would lose something someone wrote.
pub fn has_extras(text: &str) -> bool {
    text.lines().any(|line| line.contains('#') || line.trim_start().starts_with("//"))
        || is_shorthand(text)
        || has_unknown_fields(text)
}

#[derive(Deserialize)]
struct YamlConfig {
    #[serde(default)]
    rules: Option<Vec<YamlRule>>,
    #[serde(default)]
    ignore: Option<Vec<Option<String>>>,
}

#[derive(Deserialize)]
struct YamlRule {
    #[serde(default)]
    folder: Option<String>,
    #[serde(default)]
    keywords: Option<Vec<Option<String>>>,
    #[serde(default)]
    regex: Option<Vec<Option<String>>>,
    #[serde(default)]
    priority: Option<i64>,
    #[serde(default, rename = "match")]
    match_mode: Option<String>,
    #[serde(default)]
    catch_all: Option<bool>,
    #[serde(default)]
    clean: Option<bool>,
    #[serde(default)]
    rename: Option<String>,
}

const RULE_FIELDS: [&str; 8] = ["folder", "keywords", "regex", "priority", "match", "catch_all", "clean", "rename"];

fn parse_yaml(text: &str) -> Result<Config> {
    let failed = |e: serde_saphyr::Error| Error::new("invalid_config", format!("failed to parse config: {e}"));
    let yaml: Option<YamlConfig> = serde_saphyr::from_str(text).map_err(failed)?;
    let yaml = yaml.unwrap_or(YamlConfig { rules: None, ignore: None });
    let mut config = Config::default();
    if has_unknown_fields(text) {
        config.warnings.push("Config has fields Sorta doesn't know. They are ignored and kept in the file".into());
    }

    for (n, rule) in yaml.rules.unwrap_or_default().into_iter().enumerate() {
        let n = n + 1;
        let folder = rule.folder.unwrap_or_default();
        let match_all = match rule.match_mode.unwrap_or_default().to_lowercase().as_str() {
            "all" => true,
            "any" | "" => false,
            other => {
                config.warnings.push(format!("rule {n}: unknown match {other:?}, using 'any'"));
                false
            }
        };
        let mut matchers = Vec::new();
        if rule.catch_all.unwrap_or_default() {
            matchers.push(Matcher::new(Pattern::CatchAll));
        }
        let keywords = texts(rule.keywords).map(|text| Matcher::parse(&text));
        let regexes = texts(rule.regex).map(|text| {
            let (negate, source) = match text.strip_prefix('!') {
                Some(rest) => (true, rest.trim()),
                None => (false, text.as_str()),
            };
            Ok(Matcher { pattern: Pattern::Regex(compile(source)?), negate })
        });
        for matcher in keywords.chain(regexes) {
            match matcher {
                Ok(matcher) => matchers.push(matcher),
                Err(e) => config.warnings.push(format!("rule {n}: {e}")),
            }
        }
        if matchers.is_empty() {
            config.warnings.push(format!("rule {n} ({folder:?}): no valid matchers, skipping"));
            continue;
        }
        let pattern = rule.rename.filter(|text| !text.trim().is_empty()).and_then(|text| {
            let pattern = NamePattern::parse(&text);
            pattern.map_err(|e| config.warnings.push(format!("rule {n}: rename {text:?}: {e}"))).ok()
        });
        let names = Recipe { clean: rule.clean.unwrap_or_default(), pattern, ..Default::default() };
        config.rules.push(Rule { folder, priority: rule.priority.unwrap_or_default(), match_all, matchers, names });
    }
    config.ignore = texts(yaml.ignore).collect();
    Ok(config)
}

fn texts(list: Option<Vec<Option<String>>>) -> impl Iterator<Item = String> {
    list.unwrap_or_default().into_iter().flatten().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn has_unknown_fields(text: &str) -> bool {
    let Ok(serde_json::Value::Object(top)) = serde_saphyr::from_str(text) else {
        return false;
    };
    let unknown_rule = |rule: &serde_json::Value| {
        rule.as_object().is_some_and(|rule| rule.keys().any(|key| !RULE_FIELDS.contains(&key.as_str())))
    };
    top.keys().any(|key| key != "rules" && key != "ignore")
        || top.get("rules").and_then(|rules| rules.as_array()).is_some_and(|rules| rules.iter().any(unknown_rule))
}

fn is_comment(line: &str) -> bool {
    line.trim().is_empty() || line.starts_with('#') || line.starts_with("//")
}

fn is_shorthand(text: &str) -> bool {
    let is_yaml = |line: &str| line.starts_with("rules:") || line.starts_with("ignore:");
    !text.lines().any(is_yaml) && text.lines().any(|line| !is_comment(line) && line.contains('='))
}

/// Reads `Documents = .pdf, invoice` and `!ignored`, with the meaning they had in v0.7.0:
/// the first matching line wins, `*` catches the rest, and every other word is a keyword.
fn parse_shorthand(text: &str) -> Config {
    let mut config = Config::default();
    for (n, line) in text.lines().enumerate().filter(|(_, line)| !is_comment(line)) {
        let n = n + 1;
        if let Some(pattern) = line.strip_prefix('!') {
            config.ignore.push(pattern.trim().to_owned());
            continue;
        }
        let Some((folder, words)) = line.split_once('=') else {
            config.warnings.push(format!("line {n} ignored: missing '='"));
            continue;
        };
        let folder = folder.trim();
        if folder.is_empty() {
            config.warnings.push(format!("line {n} ignored: empty folder name"));
            continue;
        }
        let rule = |matchers| Rule {
            folder: folder.to_owned(),
            priority: 0,
            match_all: false,
            matchers,
            names: Recipe::default(),
        };
        let mut matchers = Vec::new();
        for word in words.split(',').map(str::trim) {
            if word.is_empty() {
                config.warnings.push(format!("line {n}: empty matcher in folder {folder:?}"));
            } else if word == "*" {
                config.rules.push(rule(vec![Matcher::new(Pattern::CatchAll)]));
            } else if word.starts_with("regex(") {
                match Matcher::parse(word) {
                    Ok(matcher) => matchers.push(matcher),
                    Err(e) => config.warnings.push(format!("line {n}: {e}")),
                }
            } else {
                matchers.push(Matcher::new(Pattern::Keyword(word.to_owned())));
            }
        }
        if !matchers.is_empty() {
            config.rules.push(rule(matchers));
        }
    }
    // `categorize` lets the later rule win, so give specific rules the opposite order. The last
    // catch-all won in v0.7.0 too.
    let (fallbacks, mut specific): (Vec<_>, Vec<_>) = config.rules.drain(..).partition(Rule::is_fallback);
    specific.reverse();
    config.rules = specific.into_iter().chain(fallbacks).collect();
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder<'a>(config: &'a Config, name: &str) -> &'a str {
        config.categorize(name).unwrap_or("-")
    }

    #[test]
    fn the_default_rules_work() {
        let config = Config::parse(DEFAULT).unwrap();
        assert!(config.warnings.is_empty(), "{:?}", config.warnings);
        assert_eq!(folder(&config, "Invoice.TXT"), "Documents");
        assert_eq!(folder(&config, "a.tar.gz"), "Archives");
        assert_eq!(folder(&config, "unknown.xyz"), "-");
        assert_eq!(config.to_yaml().lines().count(), DEFAULT.lines().count(), "written the way Sorta writes it");
    }

    #[test]
    fn priority_then_specific_then_later_wins() {
        let config = Config::parse(
            "rules:
  - {folder: Low, keywords: [.pdf]}
  - {folder: High, keywords: [tax], priority: 5}
  - {folder: Later, keywords: [.pdf]}
  - {folder: Rest, catch_all: true}
  - {folder: Never, keywords: [.pdf], priority: -1}",
        )
        .unwrap();
        assert_eq!(folder(&config, "tax.pdf"), "High");
        assert_eq!(folder(&config, "a.pdf"), "Later");
        assert_eq!(folder(&config, "a.txt"), "Rest");
    }

    #[test]
    fn match_all_negation_and_regex() {
        let config = Config::parse(
            "rules:
  - {folder: Tax, keywords: [tax, 2025, .pdf, '!draft'], match: all}
  - {folder: Go, regex: ['\\.go$']}
  - {folder: Img, keywords: ['regex(^IMG_\\d+)']}",
        )
        .unwrap();
        assert_eq!(folder(&config, "Tax-2025.pdf"), "Tax");
        assert_eq!(folder(&config, "tax-2025-draft.pdf"), "-");
        assert_eq!(folder(&config, "main.go"), "Go");
        assert_eq!(folder(&config, "main.GO"), "-");
        assert_eq!(folder(&config, "IMG_12.x"), "Img");
    }

    #[test]
    fn a_broken_rule_is_a_warning_and_a_broken_file_is_an_error() {
        let config = Config::parse(
            "color: red
rules:
  - {folder: A, keywords: ['regex(']}
  - {folder: B, keywords: [b], match: some, rename: '{nam}'}",
        )
        .unwrap();
        assert_eq!(config.rules.len(), 1);
        assert_eq!(config.warnings.len(), 5, "{:?}", config.warnings);

        for bad in ["", "rules: []", "rules: [", "rules: 3", "rules:\n  - folder: A"] {
            assert_eq!(Config::parse(bad).unwrap_err().code, "invalid_config", "{bad:?}");
        }
    }

    #[test]
    fn empty_yaml_values_are_treated_as_missing() {
        let config = Config::parse("rules:\n  - folder: A\n    keywords: [a, ~]\n    regex:\nignore:\n").unwrap();
        assert_eq!(folder(&config, "a"), "A");
    }

    #[test]
    fn written_rules_read_back_the_same() {
        let mut config = Config::parse(
            "rules:
  - {folder: 'Q: a', keywords: [.pdf, 'yes', '1.5', 'a, b', '!draft', 'regex(^\\d+ \"x\")', .7z, '']}
  - {folder: Ünï, regex: ['a$'], match: all, priority: 3}
  - {folder: Bills, keywords: [invoice], clean: true, rename: '{year}-{month} {name}'}
  - {folder: Rest, catch_all: true}
ignore: ['*.tmp', '#x']",
        )
        .unwrap();
        config.rules.push(Rule::new("New/Sub", &[" word ", "", ".md"]).unwrap());
        let text = config.to_yaml();
        let again = Config::parse(&text).unwrap();
        assert_eq!(
            format!("{:?}{:?}", config.rules, config.ignore),
            format!("{:?}{:?}", again.rules, again.ignore),
            "{text}"
        );
        assert!(!has_extras(DEFAULT) && has_extras("A = b") && has_extras("# hi\nrules: []"));
        assert!(Rule::new("../x", &["a"]).is_err() && Rule::new("x", &[" "]).is_err());
    }

    #[test]
    fn v0_7_0_files_keep_their_meaning() {
        let config = Config::parse(
            "# comment
// comment
Documents=.pdf, invoice
Pictures = .png, regex(^IMG_)
Late = .pdf
Others = *
!node_modules
nonsense
",
        )
        .unwrap();
        assert_eq!(folder(&config, "a.PDF"), "Documents", "the first line wins");
        assert_eq!(folder(&config, "a.pdf.bak"), "Documents", "words match anywhere");
        assert_eq!(folder(&config, "IMG_1"), "Pictures");
        assert_eq!(folder(&config, "zzz"), "Others");
        assert_eq!(config.ignore, ["node_modules"]);
        assert_eq!(config.warnings.len(), 1);
    }
}
