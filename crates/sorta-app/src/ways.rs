//! A folder has no rules until someone says how it should be sorted.

use sorta_core::Rules;
use sorta_core::config::Config;

use crate::lesson::Task;
use crate::state::{App, sentence};

impl App {
    /// Gives the folder on screen the rules of a template, or none. Nothing moves.
    pub fn pick_way(&mut self, way: Option<usize>) {
        if self.is_applying() {
            return;
        }
        let rules = match way {
            Some(index) => match self.templates.list.get(index) {
                Some(template) => template.rules.clone(),
                None => return,
            },
            None => Vec::new(),
        };
        let saved = self.sorta.config(Some(&self.folder.path), &Rules::Automatic).and_then(|document| {
            let config = Config { rules, ..document.config.clone() };
            self.sorta.save_rules(&document, &config)
        });
        if let Err(e) = saved {
            self.notice = Some(sentence(&e));
            return;
        }
        self.folder.asks = false;
        self.folder.picked = Some(way);
        // Without rules there is only the list of files, so it may as well be open.
        if way.is_none() {
            self.folder.toggled.insert("unmatched".into());
        }
        self.folder.plan = None;
        self.preview();
        self.did(Task::Pick);
        if way.is_none() {
            // There is nothing to move and to take back.
            self.did(Task::Move);
            self.did(Task::Undo);
        }
    }
}
