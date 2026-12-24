//! Templates are rules to pick from, one or several under a name. They do nothing by themselves: a folder gets a
//! copy of their rules, which is then its own.

use crate::t;
use serde::Deserialize;
use serde_json::Value;

use crate::config::{self, Config, Rule};
use crate::{Error, Result};

#[derive(Debug, Clone, Default)]
pub struct Template {
    /// One with a single rule can do without, and goes by that rule.
    pub name: Option<String>,
    /// The first one that fits a file wins, as in a folder.
    pub rules: Vec<Rule>,
}

impl Template {
    pub fn title(&self) -> &str {
        self.name.as_deref().or_else(|| self.rules.first().map(Rule::title)).unwrap_or_else(|| t!("Template"))
    }
}

/// A rule that puts every file in a folder for its month.
const BY_MONTH: &str = "rules:\n  - {folder: '{year}-{month}', catch_all: true}\n";

/// The ones that are there until someone changes them.
pub(crate) fn usual() -> Result<Vec<Template>> {
    let named = |name: &str, rules| Template { name: Some(name.to_owned()), rules };
    let mut by_type = Config::parse(config::DEFAULT)?.rules;
    // Too particular to start with.
    by_type.retain(|rule| rule.folder != "Installers");
    Ok(vec![named(t!("By type"), by_type), named(t!("By month"), Config::parse(BY_MONTH)?.rules)])
}

#[derive(Deserialize)]
struct File {
    templates: Option<Vec<Entry>>,
}

#[derive(Deserialize)]
struct Entry {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    rules: Vec<Value>,
}

/// Reads the file. One with only `rules` is from before templates could hold several, and each is one then.
pub(crate) fn parse(text: &str) -> Result<Vec<Template>> {
    if !text.lines().any(|line| line.starts_with("templates:")) {
        let rules = Config::parse(text)?.rules;
        return Ok(rules.into_iter().map(|rule| Template { name: None, rules: vec![rule] }).collect());
    }
    let failed = |e: serde_saphyr::Error| Error::new("invalid_config", format!("failed to read templates: {e}"));
    let file: File = serde_saphyr::from_str(text).map_err(failed)?;
    let mut templates = Vec::new();
    for entry in file.templates.unwrap_or_default() {
        if entry.rules.is_empty() {
            continue;
        }
        // Each is read the way the rules of a folder are.
        let rules = serde_json::to_string(&entry.rules).map_err(|e| Error::new("invalid_config", e.to_string()))?;
        let rules = Config::parse(&format!("top_rule_wins: true\nrules: {rules}\n"))?.rules;
        let name = entry.name.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty());
        templates.push(Template { name, rules });
    }
    Ok(templates)
}

pub(crate) fn to_yaml(templates: &[Template]) -> String {
    if templates.is_empty() {
        return "templates: []\n".to_owned();
    }
    let mut out = "templates:\n".to_owned();
    for template in templates {
        if let Some(name) = &template.name {
            out += &format!("  - name: {}\n    rules:\n", Value::from(name.as_str()));
        } else {
            out += "  - rules:\n";
        }
        let rules = Config { rules: template.rules.clone(), ..Config::default() }.to_yaml();
        let rules = rules.lines().skip_while(|line| *line != "rules:").skip(1).filter(|line| !line.is_empty());
        for line in rules {
            out += &format!("    {line}\n");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_read_back_as_they_were_written() {
        let mut templates = usual().unwrap();
        templates.push(Template {
            name: Some("School: \"notes\"".into()),
            rules: Config::parse("rules:\n  - {folder: Notes, keywords: [.pdf, lecture]}").unwrap().rules,
        });
        templates.push(Template {
            name: None,
            rules: Config::parse("rules:\n  - {folder: Pics, keywords: [.png]}").unwrap().rules,
        });
        let again = parse(&to_yaml(&templates)).unwrap();
        assert_eq!(format!("{again:?}"), format!("{templates:?}"));
        assert!(parse(&to_yaml(&[])).unwrap().is_empty());
    }

    #[test]
    fn a_file_of_rules_is_one_template_for_each() {
        let templates =
            parse("top_rule_wins: true\nrules:\n  - {folder: A, keywords: [.a]}\n  - {folder: B, keywords: [.b]}\n")
                .unwrap();
        let titles: Vec<&str> = templates.iter().map(Template::title).collect();
        assert_eq!(titles, ["A", "B"]);
    }
}
