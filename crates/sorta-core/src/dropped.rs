//! Sorting files that someone handed over one by one, from wherever they are.

use crate::t;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use uuid::Uuid;

use crate::compile::blocked_parent;
use crate::ignore::Ignore;
use crate::platform::stat;
use crate::scan::{Scan, scan_files};
use crate::sorta::{Draft, Job, Request, Root, Rules, Sorta};
use crate::together::Together;
use crate::watch::is_partial;
use crate::{Error, Mode, Plan, Result, Skipped, guard, paths};

/// The files that were dropped from one folder.
struct Origin {
    /// The folder, relative to the root of the plan. `None` for the root itself.
    rel: Option<String>,
    path: PathBuf,
    names: Vec<String>,
}

/// The folder that holds all of these.
fn common(paths: &[&Path]) -> Option<PathBuf> {
    let (first, others) = paths.split_first()?;
    first.ancestors().find(|folder| others.iter().all(|path| path.starts_with(folder))).map(Path::to_path_buf)
}

fn relative(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?.to_str()?;
    Some(if cfg!(windows) { rel.replace('\\', "/") } else { rel.to_owned() })
}

impl Sorta {
    /// Proposes sorting just these files by the rules of the folder `into`, which they may be outside of.
    /// Files that belong to one of them go along.
    ///
    /// Every file that was asked for is in the plan: with where it goes, or with why it stays.
    pub fn plan_files(&self, files: &[PathBuf], into: &Path, job: &Job) -> Result<Plan> {
        let target = self.open_root(into)?;
        let guarded = self.may_change(&target, false)?;
        let device = target.fingerprint.device;
        let mut skipped = Vec::new();
        let mut stays = |path: &Path, reason: &str| {
            skipped.push(Skipped { path: path.to_string_lossy().into_owned(), reason: reason.to_owned() });
        };

        // Only the folders on the way are real ones. A link that was dropped is still a link.
        let mut folders: BTreeMap<&Path, std::result::Result<PathBuf, String>> = BTreeMap::new();
        let mut origins: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
        for file in files {
            job.check()?;
            let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
                stays(file, t!("it is not a file"));
                continue;
            };
            let folder = folders.entry(folder).or_insert_with(|| self.may_leave(folder, &target, device));
            match (folder, name.to_str()) {
                (Err(reason), _) => stays(file, reason),
                (_, None) => stays(file, t!("Sorta can't handle its name")),
                (_, Some(name)) if is_partial(name) => {
                    stays(file, t!("Sorta leaves hidden and unfinished files alone"))
                }
                (Ok(folder), Some(name)) => origins.entry(folder.clone()).or_default().push(name.to_owned()),
            }
        }

        // A plan has one folder for all of its paths.
        let home = target.path.clone();
        let places: Vec<&Path> = origins.keys().map(PathBuf::as_path).chain([home.as_path()]).collect();
        let root =
            common(&places).ok_or_else(|| Error::new("invalid_root", t!("these files are on different disks")))?;
        let root = if root == target.path { target } else { self.open_root(&root)? };
        let into = relative(&root.path, &home).unwrap_or_default();
        let origins: Vec<Origin> = origins
            .into_iter()
            .filter_map(|(path, names)| {
                let rel = relative(&root.path, &path)?;
                Some(Origin { rel: Some(rel).filter(|rel| !rel.is_empty()), path, names })
            })
            .collect();

        let document = self.config(Some(&home), &Rules::Automatic)?;
        let ignore = Ignore::load(&home, &document.config.ignore, &self.data_dir, guarded)?;
        let mut scan = Scan::default();
        let mut together = Together::default();
        for origin in &origins {
            let found = scan_files(&origin.path, origin.rel.as_deref(), device, &ignore, job)?;
            together.add(found.files.iter());
            let by_key: HashMap<String, &str> =
                found.files.iter().map(|file| (paths::collision_key(paths::name(&file.rel)), &*file.rel)).collect();
            let here: HashSet<&str> = found.files.iter().map(|file| file.rel.as_str()).collect();
            let mut sets = HashSet::new();
            for name in &origin.names {
                let rel = paths::join(origin.rel.as_deref(), name);
                // A Mac can spell an accent in two ways, and mean the same file.
                let there = here.get(rel.as_str()).or_else(|| by_key.get(&paths::collision_key(name)));
                match there
                    .filter(|_| paths::ancestors(&rel).all(|folder| ignore.explain(folder, folder != rel).is_none()))
                {
                    Some(there) => _ = sets.insert(together.leader(there).map_or(*there, String::as_str)),
                    None => {
                        let known = found.skipped.iter().find(|skipped| skipped.path == rel);
                        let gone = stat(&origin.path.join(name)).is_err();
                        let reason = match known {
                            Some(skipped) => skipped.reason.as_str(),
                            None if gone => t!("it is no longer there"),
                            None => t!("your rules say to leave it alone"),
                        };
                        skipped.push(Skipped { path: rel, reason: reason.to_owned() });
                    }
                }
            }
            let ours = |rel: &str| sets.contains(together.leader(rel).map_or(rel, String::as_str));
            scan.files.extend(found.files.iter().filter(|file| ours(&file.rel)).cloned());
            scan.pages.extend(found.pages);
        }

        let asked: Vec<String> = scan.files.iter().map(|file| file.rel.clone()).collect();
        let mut draft = Draft {
            id: Uuid::new_v4().to_string(),
            mode: Mode::Sort,
            root,
            into,
            config: document.config,
            scan,
            inner: Default::default(),
            ignore,
            operations: Vec::new(),
            groups: Vec::new(),
            skipped,
            unmatched: Vec::new(),
            pending: Vec::new(),
            warnings: document.warnings,
            together,
            following: Vec::new(),
            copies: Default::default(),
            folder_copies: Vec::new(),
            optional: Default::default(),
            above: Vec::new(),
            unread: Vec::new(),
            left: Vec::new(),
            zips: Default::default(),
        };
        let files = std::mem::take(&mut draft.scan.files);
        let mut candidates = draft.sort_candidates(files, Vec::new(), &Request::default(), self, job)?;
        draft.name_candidates(&mut candidates, &BTreeMap::new(), &self.details, job)?;
        draft.add(candidates, job)?;
        let mut plan = draft.finish(self)?;
        let named: HashSet<&String> = plan.operations.iter().map(|op| &op.source).collect();
        let named: HashSet<&String> =
            named.into_iter().chain(plan.skipped.iter().map(|skipped| &skipped.path)).chain(&plan.unmatched).collect();
        let at_home: Vec<_> = asked.into_iter().filter(|rel| !named.contains(rel)).collect();
        let reason = t!("it is already where your rules want it");
        plan.skipped.extend(at_home.into_iter().map(|path| Skipped { path, reason: reason.into() }));
        plan.dropped = true;
        plan.created_at = Timestamp::now();
        Ok(plan)
    }

    /// The real path of a folder, if files may be taken out of it, or why not.
    fn may_leave(&self, folder: &Path, target: &Root, device: u64) -> std::result::Result<PathBuf, String> {
        let gone = |_| t!("it is no longer there").to_owned();
        let folder = crate::platform::canonical(folder).map_err(gone)?;
        if stat(&folder).map_err(gone)?.device != device {
            return Err(t!("it is on another disk").into());
        }
        if folder.components().any(|part| part.as_os_str().to_str().is_none_or(paths::is_reserved)) {
            return Err(t!("Sorta keeps it in a folder of its own").into());
        }
        let closed = match relative(&target.path, &folder) {
            // Someone may have allowed the folder that this one is in.
            Some(rel) if rel.is_empty() => None,
            Some(rel) if blocked_parent(&target.path, &format!("{rel}/file"), &mut HashMap::new()).is_some() => {
                return Err(t!("it is on another disk").into());
            }
            Some(rel) => guard::closed_above(&target.path, &rel, true)
                .map(|(folder, kind)| t!("“{folder}” is {kind}", folder = paths::name(folder), kind = kind)),
            None => guard::check(&folder).err().map(|error| match &*error.code {
                "system_folder" => t!("it belongs to the system").into(),
                _ => t!("it is part of a project or an app").into(),
            }),
        };
        closed.map_or(Ok(folder), Err)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;
    use crate::{Kind, config};

    struct Setup {
        _dir: tempfile::TempDir,
        home: PathBuf,
        sorta: Sorta,
    }

    fn setup(files: &[&str]) -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let home = dunce::canonicalize(dir.path()).unwrap().join("ann");
        fs::create_dir_all(home.join("Downloads")).unwrap();
        for rel in files {
            fs::create_dir_all(home.join(rel).parent().unwrap()).unwrap();
            fs::write(home.join(rel), rel).unwrap();
        }
        let sorta = Sorta::new(dir.path().join("data"));
        sorta.save_config(&sorta.global_config_path(), config::DEFAULT).unwrap();
        Setup { sorta, _dir: dir, home }
    }

    impl Setup {
        fn plan(&self, files: &[&str]) -> Plan {
            let files: Vec<_> = files.iter().map(|rel| self.home.join(rel)).collect();
            self.sorta.plan_files(&files, &self.home.join("Downloads"), &Job::default()).unwrap()
        }

        fn has(&self, rel: &str) -> bool {
            self.home.join(rel).exists()
        }
    }

    fn why<'a>(plan: &'a Plan, name: &str) -> &'a str {
        plan.skipped.iter().find(|s| s.path.ends_with(name)).map_or("", |s| &s.reason)
    }

    #[test]
    fn only_the_dropped_files_move_and_go_back() {
        let t = setup(&["Downloads/a.pdf", "Downloads/b.pdf", "Downloads/deep/c.png"]);
        let plan = t.plan(&["Downloads/a.pdf", "Downloads/deep/c.png"]);
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(record.dropped && record.into.is_empty());
        assert!(t.has("Downloads/Documents/a.pdf") && t.has("Downloads/Images/c.png") && t.has("Downloads/b.pdf"));
        assert_eq!(why(&t.plan(&["Downloads/Documents/a.pdf"]), "a.pdf"), t!("it is already where your rules want it"));
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert!(t.has("Downloads/a.pdf") && t.has("Downloads/deep/c.png") && !t.has("Downloads/Images"));
    }

    #[test]
    fn files_from_elsewhere_go_into_the_folder_and_back() {
        let t = setup(&["Work/plan/a.pdf", "Work/plan/b.png", "Work/odd.xyz", "Work/stays.pdf"]);
        let plan = t.plan(&["Work/plan/a.pdf", "Work/plan/b.png", "Work/odd.xyz"]);
        assert_eq!((plan.into.as_str(), plan.unmatched.as_slice()), ("Downloads", &["Work/odd.xyz".to_owned()][..]));
        let record = t.sorta.apply(&plan, None, &Job::default()).unwrap();
        assert!(t.has("Downloads/Documents/a.pdf") && t.has("Downloads/Images/b.png"));
        assert!(t.has("Work/odd.xyz") && t.has("Work/stays.pdf"));

        // It belongs to the history of Downloads.
        let downloads = t.home.join("Downloads");
        assert_eq!(record.folder(), downloads.to_str().unwrap());
        assert_eq!(t.sorta.last_to_undo(&downloads).unwrap().unwrap().id, record.id);
        let past = t.sorta.look_back(9, &HashSet::new()).unwrap();
        assert!(past[0].is_complete && past[0].can_undo());

        fs::remove_dir(t.home.join("Work/plan")).unwrap();
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert!(t.has("Work/plan/a.pdf") && t.has("Work/plan/b.png") && !t.has("Downloads/Documents"));
        assert!(!t.sorta.look_back(9, &HashSet::new()).unwrap()[1].can_sort());
        assert_eq!(t.sorta.sort_again(&record.id, None, &Job::default()).unwrap_err().code, "nothing_to_sort");
    }

    #[test]
    fn a_folder_uses_its_own_rules_and_names() {
        let t = setup(&["Work/bill (1).pdf"]);
        let downloads = t.home.join("Downloads");
        let rules = "rules:\n  - {folder: 'Bills/{year}', keywords: [.pdf], clean: true}";
        fs::create_dir(downloads.join(".sorta")).unwrap();
        fs::write(downloads.join(".sorta/config"), rules).unwrap();
        let plan = t.plan(&["Work/bill (1).pdf"]);
        let to = &plan.operations[0].destination;
        assert!(to.starts_with("Downloads/Bills/2") && to.ends_with("/bill.pdf"), "{to}");
    }

    #[test]
    fn each_folder_keeps_its_own_rules() {
        let t = setup(&["Work/a.txt", "Shut/b.txt"]);
        let first = |folder: &Path| {
            let document = t.sorta.config(Some(folder), &Rules::Automatic).unwrap();
            (document.config.rules[0].folder.clone(), document)
        };
        let (work, shut) = (t.home.join("Work"), t.home.join("Shut"));
        t.sorta.save_config(&t.sorta.global_config_path(), "Shared = .txt").unwrap();
        // Something in the way is like a folder that nobody may write to.
        fs::write(shut.join(".sorta"), "").unwrap();
        let ours = Sorta::new(t.home.join(".sorta"));
        for (sorta, folder) in [(&t.sorta, &work), (&t.sorta, &shut), (&ours, &t.home)] {
            let mut document = sorta.config(Some(folder), &Rules::Automatic).unwrap();
            // The home folder's Sorta has no shared rules, so this one starts without any.
            if document.config.rules.is_empty() {
                document.config = config::Config::parse("Shared = .txt").unwrap();
            }
            for name in ["One", "Two"] {
                document.config.rules[0].folder = name.into();
                let config = document.config.clone();
                document = sorta.save_rules(&document, &config).unwrap();
                let again = sorta.config(Some(folder), &Rules::Automatic).unwrap();
                assert_eq!(again.config.rules[0].folder, name);
            }
            assert!(sorta.has_own_rules(folder) && sorta.give_own_rules(folder, &Rules::Automatic).is_err());
        }
        assert!(work.join(".sorta/config").is_file());
        assert!(!ours.global_config_path().exists(), "the rules of the home folder are only for that one");
        assert_eq!(first(&t.home.join("Downloads")).0, "Shared", "one without rules starts with the old ones");
        assert_eq!(fs::read_to_string(t.sorta.global_config_path()).unwrap(), "Shared = .txt");
        assert!(t.sorta.start_over(&work).unwrap().unwrap().is_file());
        let empty = t.sorta.config(Some(&work), &Rules::Automatic).unwrap().config.rules;
        assert!(empty.is_empty() && t.sorta.has_own_rules(&work), "starting over takes every rule");
    }

    #[test]
    fn what_stays_says_why() {
        let t = setup(&[
            "code/.git/HEAD",
            "code/src/icon.png",
            "Downloads/site/package.json",
            "Downloads/site/index.js",
            "Downloads/site/logo.png",
            "Downloads/half.pdf.part",
            "Downloads/a.pdf",
            "Downloads/Documents/a.pdf",
        ]);
        let plan = t.plan(&[
            "code/src/icon.png",
            "Downloads/site/logo.png",
            "Downloads/half.pdf.part",
            "Downloads/a.pdf",
            "Downloads/gone.pdf",
            "nowhere/x.pdf",
        ]);
        let moves: Vec<_> = plan.operations.iter().map(|op| op.destination.as_str()).collect();
        assert_eq!(moves, ["Documents/a 2.pdf"]);
        assert_eq!(why(&plan, "icon.png"), "it is part of a project or an app");
        assert_eq!(why(&plan, "logo.png"), "“site” is a project");
        assert_eq!(why(&plan, "half.pdf.part"), "Sorta leaves hidden and unfinished files alone");
        assert_eq!(why(&plan, "gone.pdf"), "it is no longer there");
        assert_eq!(why(&plan, "x.pdf"), "it is no longer there");
    }

    #[test]
    fn files_that_belong_together_go_along() {
        let t = setup(&["Phone/IMG_2041.HEIC", "Phone/IMG_2041.MOV", "Phone/IMG_2042.HEIC"]);
        let plan = t.plan(&["Phone/IMG_2041.MOV"]);
        let to: Vec<&str> = plan.operations.iter().map(|op| op.destination.as_str()).collect();
        assert_eq!(to, ["Downloads/Images/IMG_2041.HEIC", "Downloads/Images/IMG_2041.MOV"]);
    }

    #[test]
    fn a_thousand_files_are_one_change() {
        let names: Vec<String> = (0..1000).map(|i| format!("Work/{i}.pdf")).collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        let t = setup(&names);
        let record = t.sorta.apply(&t.plan(&names), None, &Job::default()).unwrap();
        assert_eq!(record.summary(), "Moved 1,000 files");
        assert!(record.operations.iter().all(|op| op.kind == Kind::Move));
        assert_eq!(t.sorta.records(None).unwrap().len(), 1);
    }

    /// On a Mac, temporary files and the home folder have nothing in common but the top of the disk.
    #[test]
    fn files_can_come_from_far_away() {
        let Some(home) = std::env::home_dir().filter(|home| home.is_dir()) else { return };
        let Ok(near) = tempfile::tempdir_in(home) else { return };
        let far = tempfile::tempdir().unwrap();
        let device = |path: &Path| stat(path).unwrap().device;
        if device(near.path()) != device(far.path()) {
            return;
        }
        fs::write(far.path().join("Screenshot.png"), "png").unwrap();
        let sorta = Sorta::new(far.path().join("data"));
        sorta.save_config(&sorta.global_config_path(), config::DEFAULT).unwrap();
        let plan = sorta.plan_files(&[far.path().join("Screenshot.png")], near.path(), &Job::default()).unwrap();
        let record = sorta.apply(&plan, None, &Job::default()).unwrap();
        assert_eq!(record.operations.len(), 1, "{:?} {:?}", plan.skipped, record.skipped);
        assert!(near.path().join("Images/Screenshot.png").exists());
        sorta.apply(&sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert!(far.path().join("Screenshot.png").exists());
    }
}
