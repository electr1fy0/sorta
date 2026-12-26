//! Rules to pick from, one or several under a name. A template does nothing by itself: a folder gets a copy of its
//! rules, which are then its own.

use sorta_core::t;
use std::path::PathBuf;

use rune::TextEdit;
use rune_kit::SortableState;
use sorta_core::config::{Config, Rule};
use sorta_core::{Error, Result, Rules, Sorta, Template};

use crate::rows::file_name;
use crate::state::{App, Page, sentence};

#[derive(Default)]
pub struct Templates {
    pub list: Vec<Template>,
    /// The folders that have a rule like each rule of each template.
    pub used: Vec<Vec<Vec<PathBuf>>>,
    /// The one that shows its rules.
    pub open: Option<usize>,
    /// The name of the open one, while someone types it.
    pub name: TextEdit,
    /// The one whose menu is open.
    pub menu: Option<usize>,
    /// The rule of the folder whose menu of templates is open.
    pub keep: Option<usize>,
    /// The name for a template of all rules of the folder, while it is asked for.
    pub naming: Option<TextEdit>,
    /// The rule of the open one that is being dragged.
    pub sorting: SortableState,
    pub error: Option<String>,
    pub changed: Option<Changed>,
}

/// A rule of a template that was changed, while folders have it like it was before.
pub struct Changed {
    pub old: Rule,
    new: Rule,
    /// Whether each one gets the change too.
    pub folders: Vec<(PathBuf, bool)>,
}

/// Which of the folders have a rule like each one.
fn folders_with(sorta: &Sorta, folders: &[PathBuf], templates: &[Template]) -> Vec<Vec<Vec<PathBuf>>> {
    let mut used: Vec<Vec<Vec<PathBuf>>> =
        templates.iter().map(|template| vec![Vec::new(); template.rules.len()]).collect();
    for folder in folders {
        let Ok(document) = sorta.config(Some(folder), &Rules::Automatic) else { continue };
        for (template, used) in templates.iter().zip(&mut used) {
            for (rule, used) in template.rules.iter().zip(used) {
                if document.config.rules.iter().any(|own| own.same_as(rule)) {
                    used.push(folder.clone());
                }
            }
        }
    }
    used
}

/// A name that no other template has, such as `School 2`.
fn free_name(list: &[Template], wanted: &str) -> String {
    let taken = |name: &str| list.iter().any(|template| template.title().to_lowercase() == name.to_lowercase());
    let numbered = (2..).map(|n| format!("{wanted} {n}"));
    std::iter::once(wanted.to_owned()).chain(numbered).find(|name| !taken(name)).unwrap_or_default()
}

fn kept(into: Option<usize>) -> &'static str {
    if into.is_some() { t!("Added to the template.") } else { t!("Saved as a template.") }
}

fn gone() -> Error {
    Error::new("template_not_found", t!("This template is gone"))
}

/// Adds a rule to a template, where it wins over the others. Several rules go by a name.
fn put(template: &mut Template, rule: Rule) -> Result<()> {
    if template.rules.iter().any(|own| own.same_as(&rule)) {
        return Err(Error::new("template_exists", t!("It is in that template already")));
    }
    if template.name.is_none() {
        template.name = Some(template.title().to_owned());
    }
    let mut rules = Config { rules: std::mem::take(&mut template.rules), ..Config::default() };
    rules.add(rule);
    template.rules = rules.rules;
    Ok(())
}

impl App {
    /// Reads the templates, which stand next to the rules, and looks which folders have them.
    pub fn load_templates(&mut self) {
        match self.sorta.templates() {
            Ok(list) => self.templates.list = list,
            Err(e) => self.templates.error = Some(sentence(&e)),
        }
        if self.templates.open.is_some_and(|open| open >= self.templates.list.len()) {
            self.templates.open = None;
        }
        self.templates.used.clear();
        let list = self.templates.list.clone();
        let folders: Vec<PathBuf> = self.settings.folders.iter().map(|folder| folder.path.clone()).collect();
        // A folder on a drive that is gone can take long to answer.
        self.run(move |sorta, link| {
            let used = folders_with(sorta, &folders, &list);
            link.send(move |app| {
                let lengths = app.templates.list.iter().map(|template| template.rules.len());
                if lengths.eq(used.iter().map(Vec::len)) {
                    app.templates.used = used;
                }
            });
        });
    }

    /// Whether the folder on the page has a rule like this one already. It can look into folders inside or not.
    pub fn has_rule(&self, rule: &Rule) -> bool {
        let plain = |rule: &Rule| Rule { subfolders: false, ..rule.clone() };
        let rule = plain(rule);
        let document = self.rules.document.as_ref();
        document.is_some_and(|document| document.config.rules.iter().any(|own| plain(own).same_as(&rule)))
    }

    /// Changes the list of templates and writes it.
    fn change_templates(&mut self, change: impl FnOnce(&mut Vec<Template>) -> Result<()>) -> Result<()> {
        let mut list = self.sorta.templates()?;
        change(&mut list)?;
        self.sorta.save_templates(&list)?;
        self.load_templates();
        Ok(())
    }

    fn try_templates(&mut self, change: impl FnOnce(&mut Vec<Template>) -> Result<()>) {
        self.templates.error = self.change_templates(change).err().map(|e| sentence(&e));
    }

    /// Gives the folder on the page copies of these rules that it lacks, on top and in their order.
    fn use_rules(&mut self, rules: Vec<Rule>) {
        let missing: Vec<Rule> = rules.into_iter().filter(|rule| !self.has_rule(rule)).collect();
        if missing.is_empty() {
            return;
        }
        let saved = self.save_rules(|config| missing.into_iter().rev().for_each(|rule| config.add(rule)));
        self.templates.error = saved.err().map(|e| sentence(&e));
    }

    pub fn use_template(&mut self, index: usize) {
        let rules = self.templates.list.get(index).map(|template| template.rules.clone());
        self.use_rules(rules.unwrap_or_default());
    }

    pub fn use_template_rule(&mut self, index: usize, rule: usize) {
        let rule = self.templates.list.get(index).and_then(|template| template.rules.get(rule));
        self.use_rules(rule.cloned().into_iter().collect());
    }

    /// Shows the rules of a template, or hides them.
    pub fn open_template(&mut self, index: usize) {
        self.rename_template();
        let shown = (self.templates.open != Some(index)).then_some(index);
        let template = shown.and_then(|index| self.templates.list.get(index));
        self.templates.name = TextEdit::new(template.map(|template| template.title().to_owned()).unwrap_or_default());
        self.templates.open = shown;
    }

    /// Keeps what was typed as the name of the open template.
    pub fn rename_template(&mut self) {
        let Some(index) = self.templates.open else { return };
        let Some(template) = self.templates.list.get(index) else { return };
        let name = self.templates.name.text.trim().to_owned();
        if name == template.title() {
            return;
        }
        // Several rules can't do without one.
        if name.is_empty() && template.rules.len() > 1 {
            self.templates.name = TextEdit::new(template.title());
            return;
        }
        self.try_templates(|list| {
            let others = list.iter().enumerate().filter(|(i, _)| *i != index);
            let others: Vec<Template> = others.map(|(_, template)| template.clone()).collect();
            if !name.is_empty() && free_name(&others, &name) != name {
                return Err(Error::new(
                    "template_exists",
                    t!("You have a template called {name} already", name = name),
                ));
            }
            list.get_mut(index).ok_or_else(gone)?.name = Some(name).filter(|name| !name.is_empty());
            Ok(())
        });
    }

    pub fn duplicate_template(&mut self, index: usize) {
        self.try_templates(|list| {
            let mut copy = list.get(index).ok_or_else(gone)?.clone();
            copy.name = Some(free_name(list, &t!("{name} copy", name = copy.title())));
            list.insert(index + 1, copy);
            Ok(())
        });
        self.templates.open = None;
        if self.templates.error.is_none() {
            self.open_template(index + 1);
        }
    }

    pub fn delete_template(&mut self, index: usize) {
        self.templates.open = None;
        self.try_templates(|list| {
            if index < list.len() {
                list.remove(index);
            }
            Ok(())
        });
    }

    /// Takes a rule out of a template. Without any rule the template is gone.
    pub fn delete_template_rule(&mut self, index: usize, rule: usize) {
        let alone = self.templates.list.get(index).is_some_and(|template| template.rules.len() <= 1);
        if alone {
            return self.delete_template(index);
        }
        self.try_templates(|list| {
            let template = list.get_mut(index).ok_or_else(gone)?;
            if rule < template.rules.len() {
                template.rules.remove(rule);
            }
            Ok(())
        });
    }

    pub fn move_template_rule(&mut self, index: usize, from: usize, to: usize) {
        self.try_templates(|list| {
            let template = list.get_mut(index).ok_or_else(gone)?;
            let mut rules = Config { rules: std::mem::take(&mut template.rules), ..Config::default() };
            rules.move_rule(from, to);
            template.rules = rules.rules;
            Ok(())
        });
    }

    /// Keeps a rule as a template: a new one, or one more in a template that is there.
    pub fn keep_rule(&mut self, rule: Rule, into: Option<usize>) -> Result<()> {
        self.change_templates(|list| {
            match into {
                Some(index) => {
                    let template = list.get_mut(index).ok_or_else(gone)?;
                    put(template, rule)?;
                }
                None => {
                    if list.iter().any(|one| matches!(one.rules.as_slice(), [only] if only.same_as(&rule))) {
                        return Err(Error::new("template_exists", t!("It already is a template")));
                    }
                    list.push(Template { name: None, rules: vec![rule] });
                }
            }
            Ok(())
        })
    }

    /// Keeps a rule of the folder on the page as a template.
    pub fn keep_folder_rule(&mut self, index: usize, into: Option<usize>) {
        let rule = self.rules.document.as_ref().and_then(|document| document.config.rules.get(index));
        let Some(rule) = rule.cloned() else { return };
        match self.keep_rule(rule, into) {
            Ok(()) => (self.notice, self.templates.error) = (Some(kept(into).to_owned()), None),
            Err(e) => self.templates.error = Some(sentence(&e)),
        }
    }

    /// Asks for the name of a template with all rules of the folder on the page.
    pub fn name_folder_template(&mut self) {
        let name = free_name(&self.templates.list, self.rules_owner());
        self.templates.naming = Some(TextEdit::new(name));
    }

    pub fn save_folder_template(&mut self) {
        let Some(name) = self.templates.naming.as_ref().map(|name| name.text.trim().to_owned()) else { return };
        let Some(document) = &self.rules.document else { return };
        let rules = document.config.rules.clone();
        if name.is_empty() {
            return;
        }
        self.try_templates(|list| {
            if free_name(list, &name) != name {
                return Err(Error::new(
                    "template_exists",
                    t!("You have a template called {name} already", name = name),
                ));
            }
            list.push(Template { name: Some(name.clone()), rules });
            Ok(())
        });
        if self.templates.error.is_none() {
            self.templates.naming = None;
        }
    }

    /// Keeps the rule in the editor as a template.
    pub fn save_as_template(&mut self, into: Option<usize>) {
        match self.rule.rule(false).and_then(|rule| self.keep_rule(rule, into)) {
            Ok(()) => (self.rule.note, self.rule.error) = (Some(kept(into)), None),
            Err(e) => self.rule.error = Some(sentence(&e)),
        }
    }

    /// Opens a rule of a template in the builder.
    pub fn change_template_rule(&mut self, index: usize, rule: usize) {
        let Some(old) = self.templates.list.get(index).and_then(|template| template.rules.get(rule)).cloned() else {
            return;
        };
        self.build_template(Some(index), Some((rule, &old)));
    }

    /// Opens the builder for a template that isn't there yet.
    pub fn new_template(&mut self) {
        self.build_template(None, None);
    }

    /// Opens the builder for one more rule of a template.
    pub fn add_template_rule(&mut self, index: usize) {
        self.build_template(Some(index), None);
    }

    /// Saves the rule of a template in the editor. If folders have it like it was, someone decides about them next.
    pub fn save_template_rule(&mut self, into: Option<usize>, rule: Option<usize>, new: Rule) -> Result<()> {
        let (Some(index), Some(at)) = (into, rule) else {
            self.keep_rule(new, into)?;
            if into.is_none() && self.page == Page::Rules {
                self.templates.open = None;
            }
            return Ok(());
        };
        let old = self.templates.list.get(index).and_then(|template| template.rules.get(at)).cloned();
        let old = old.ok_or_else(gone)?;
        let folders = self.templates.used.get(index).and_then(|used| used.get(at)).cloned().unwrap_or_default();
        self.change_templates(|list| {
            let template = list.get_mut(index).ok_or_else(gone)?;
            let mut rules = Config { rules: std::mem::take(&mut template.rules), ..Config::default() };
            rules.replace(at, new.clone());
            template.rules = rules.rules;
            Ok(())
        })?;
        if !folders.is_empty() && !old.same_as(&new) {
            let folders = folders.into_iter().map(|folder| (folder, true)).collect();
            self.templates.changed = Some(Changed { old, new, folders });
        }
        Ok(())
    }

    /// Changes the rule in the folders that are ticked too, or in none.
    pub fn update_folders(&mut self, update: bool) {
        let Some(changed) = self.templates.changed.take() else { return };
        self.templates.error = None;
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
                let why = format!("{} {}", t!("{name} keeps its rule.", name = name), sentence(&e));
                // Each folder that keeps its rule is said.
                let said = self.templates.error.take().map_or(why.clone(), |said| format!("{said} {why}"));
                self.templates.error = Some(said);
            }
        }
        self.load_rules(self.rules.root.clone());
        self.preview_rules();
        self.load_templates();
    }
}
