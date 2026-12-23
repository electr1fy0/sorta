//! Rules to pick from. A template does nothing by itself: a folder gets a copy of it, which is then its own.

use std::collections::BTreeSet;
use std::path::PathBuf;

use sorta_core::config::{Config, Rule};
use sorta_core::{ConfigDocument, Error, Result, Rules, Sorta};

use crate::rows::file_name;
use crate::rule::RuleEditor;
use crate::state::{App, Page, sentence};

#[derive(Default)]
pub struct Templates {
    /// The templates are on screen, to pick some for the folder on the page.
    pub open: bool,
    pub document: Option<ConfigDocument>,
    pub ticked: BTreeSet<usize>,
    /// The folders that have a rule like each template.
    pub used: Vec<Vec<PathBuf>>,
    pub error: Option<String>,
    pub changed: Option<Changed>,
}

/// A template that was changed, while folders have a rule like it was before.
pub struct Changed {
    pub old: Rule,
    new: Rule,
    /// Whether each one gets the change too.
    pub folders: Vec<(PathBuf, bool)>,
}

/// Which of the folders have a rule like this.
fn folders_with(sorta: &Sorta, folders: &[PathBuf], rules: &[Rule]) -> Vec<Vec<PathBuf>> {
    let mut used = vec![Vec::new(); rules.len()];
    for folder in folders {
        let Ok(document) = sorta.config(Some(folder), &Rules::Automatic) else { continue };
        for (rule, used) in rules.iter().zip(&mut used) {
            if document.config.rules.iter().any(|own| own.same_as(rule)) {
                used.push(folder.clone());
            }
        }
    }
    used
}

impl Templates {
    pub fn rules(&self) -> &[Rule] {
        self.document.as_ref().map(|document| document.config.rules.as_slice()).unwrap_or_default()
    }
}

impl App {
    /// Shows the templates for the folder on the page with rules.
    pub fn open_templates(&mut self) {
        if self.page != Page::Rules || self.rules.document.is_none() {
            self.open_rules((self.page == Page::Folder).then(|| self.folder.path.clone()));
        }
        self.templates = Templates { open: true, ..Templates::default() };
        self.load_templates();
    }

    fn load_templates(&mut self) {
        match self.sorta.templates() {
            Ok(document) => self.templates.document = Some(document),
            Err(e) => self.templates.error = Some(sentence(&e)),
        }
        let rules = self.templates.rules().to_vec();
        let folders: Vec<PathBuf> = self.settings.folders.iter().map(|folder| folder.path.clone()).collect();
        // A folder on a drive that is gone can take long to answer.
        self.run(move |sorta, link| {
            let used = folders_with(sorta, &folders, &rules);
            link.send(move |app| {
                if app.templates.rules().len() == used.len() {
                    app.templates.used = used;
                }
            });
        });
    }

    pub fn close_templates(&mut self) {
        self.templates = Templates::default();
    }

    /// Whether the folder on the page has a rule like this one already.
    pub fn has_rule(&self, rule: &Rule) -> bool {
        self.rules.document.as_ref().is_some_and(|document| document.config.rules.iter().any(|own| own.same_as(rule)))
    }

    pub fn tick_template(&mut self, index: usize) {
        if !self.templates.ticked.remove(&index) {
            self.templates.ticked.insert(index);
        }
    }

    /// Gives the folder on the page a copy of each template that is ticked.
    pub fn use_templates(&mut self) {
        let ticked = self.templates.ticked.iter().filter_map(|i| self.templates.rules().get(*i));
        let rules: Vec<Rule> = ticked.cloned().collect();
        // Each goes on top, and the first one should end up highest.
        match self.save_rules(|config| rules.into_iter().rev().for_each(|rule| config.add(rule))) {
            Ok(()) => self.close_templates(),
            Err(e) => self.templates.error = Some(sentence(&e)),
        }
    }

    fn save_templates(&mut self, change: impl FnOnce(&mut Config)) -> Result<()> {
        let mut config = self.sorta.templates()?.config;
        change(&mut config);
        self.sorta.save_templates(&config)
    }

    /// Keeps the rule in the editor as a template too.
    pub fn save_as_template(&mut self) {
        let saved = self.rule.rule("", false).and_then(|rule| {
            if self.sorta.templates()?.config.rules.iter().any(|other| other.same_as(&rule)) {
                return Ok("It already is a template.");
            }
            self.save_templates(|config| config.add(rule))?;
            Ok("Saved as a template.")
        });
        match saved {
            Ok(note) => (self.rule.note, self.rule.error) = (Some(note), None),
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    pub fn change_template(&mut self, index: usize) {
        let Some(rule) = self.templates.rules().get(index) else { return };
        let mut editor = RuleEditor::of(rule);
        (editor.open, editor.index, editor.template) = (true, Some(index), true);
        self.rule = editor;
        self.templates.open = false;
        self.try_rule();
    }

    /// Saves the template in the editor. If folders have a rule like it was, someone decides about them next.
    pub fn save_template(&mut self, index: usize, new: Rule) -> Result<()> {
        let old = self.templates.rules().get(index).cloned();
        let old = old.ok_or_else(|| Error::new("rule_not_found", "this template is gone"))?;
        let folders = self.templates.used.get(index).cloned().unwrap_or_default();
        self.save_templates(|config| config.replace(index, new.clone()))?;
        if !folders.is_empty() && !old.same_as(&new) {
            let folders = folders.into_iter().map(|folder| (folder, true)).collect();
            self.templates.changed = Some(Changed { old, new, folders });
        }
        self.load_templates();
        Ok(())
    }

    /// Changes the rule in the folders that are ticked too, or in none.
    pub fn update_folders(&mut self, update: bool) {
        let Some(changed) = self.templates.changed.take() else { return };
        for (folder, _) in changed.folders.iter().filter(|(_, ticked)| update && *ticked) {
            let updated = self.sorta.config(Some(folder), &Rules::Automatic).and_then(|document| {
                let mut config = document.config.clone();
                let Some(index) = config.rules.iter().position(|rule| rule.same_as(&changed.old)) else {
                    return Ok(());
                };
                let own = &config.rules[index];
                // A name that the folder chose itself stays.
                let renamed = own.name != changed.old.name;
                let name = if renamed { own.name.clone() } else { changed.new.name.clone() };
                config.replace(index, Rule { name, off: own.off, ..changed.new.clone() });
                self.sorta.save_rules(&document, &config).map(|_| ())
            });
            if let Err(e) = updated {
                let name = file_name(&folder.to_string_lossy()).to_owned();
                self.templates.error = Some(format!("{name} keeps its rule. {}", sentence(&e)));
            }
        }
        self.load_rules(self.rules.root.clone());
        self.preview_rules();
        self.load_templates();
    }

    pub fn delete_template(&mut self, index: usize) {
        if self.templates.rules().len() <= 1 {
            self.templates.error = Some("Keep at least one template.".into());
            return;
        }
        let deleted = self.save_templates(|config| _ = config.rules.remove(index));
        self.templates.error = deleted.err().map(|e| sentence(&e));
        self.templates.ticked.clear();
        self.load_templates();
    }
}
