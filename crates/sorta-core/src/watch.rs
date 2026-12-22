//! Keeping a folder tidy as files arrive.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::hash::{sha256, write_atomic};
use crate::platform::stat;
use crate::sorta::{Draft, Job, Request, Root, Sorta};
use crate::{Error, Fingerprint, Kind, Mode, Record, Result, paths};

/// How long a file must stay the same before it is moved, so downloads can finish.
const SETTLE: Duration = Duration::from_secs(5);

/// A folder whose new files are sorted. Files that were there first are left for the user.
#[derive(Debug)]
pub struct Watch {
    root: PathBuf,
    saved: PathBuf,
    /// Names and inodes of files to leave alone.
    known: BTreeSet<(String, u64)>,
    waiting: HashMap<String, (Fingerprint, Instant)>,
    folder_time: Option<i64>,
    settle: Duration,
}

/// A file that a browser or another program is still writing.
fn is_unfinished(rel: &str, size: u64, names: &BTreeSet<&str>) -> bool {
    const PARTIAL: [&str; 6] = [".part", ".partial", ".crdownload", ".download", ".tmp", ".icloud"];
    let lower = rel.to_lowercase();
    size == 0
        || lower.starts_with('.')
        || lower.ends_with('~')
        || PARTIAL.iter().any(|end| lower.ends_with(end) || names.contains(format!("{rel}{end}").as_str()))
}

impl Sorta {
    fn watch_path(&self, root: &Path) -> PathBuf {
        self.data_dir().join("watched").join(format!("{}.json", &sha256(root.to_string_lossy().as_ref())[..16]))
    }

    /// Starts watching a folder, or carries on from last time.
    pub fn watch(&self, root: &Path) -> Result<Watch> {
        let root = Root::open(root)?.path;
        let saved = self.watch_path(&root);
        let mut watch =
            Watch { known: BTreeSet::new(), waiting: HashMap::new(), folder_time: None, settle: SETTLE, root, saved };
        match std::fs::read(&watch.saved).ok().and_then(|data| serde_json::from_slice(&data).ok()) {
            Some(known) => watch.known = known,
            None => {
                let request = Request { root: watch.root.clone(), ..Default::default() };
                let draft = Draft::new(self, &request, Mode::Sort, &Job::default())?;
                watch.known = draft.scan.files.into_iter().map(|file| (file.rel, file.fingerprint.inode)).collect();
                watch.save()?;
            }
        }
        Ok(watch)
    }

    /// Forgets which files were there, so watching again starts fresh.
    pub fn stop_watching(&self, root: &Path) {
        let root = dunce::canonicalize(root).unwrap_or_else(|_| root.to_owned());
        std::fs::remove_file(self.watch_path(&root)).ok();
    }

    /// Sorts files that arrived and are complete. Call it every few seconds.
    pub fn sort_arrivals(&self, watch: &mut Watch, job: &Job) -> Result<Option<Record>> {
        let folder_time = stat(&watch.root).map_err(|e| Error::io(&watch.root, &e))?.mod_time;
        if watch.folder_time == Some(folder_time) && watch.waiting.is_empty() {
            return Ok(None);
        }
        let request = Request { root: watch.root.clone(), ..Default::default() };
        let mut draft = Draft::new(self, &request, Mode::Sort, job)?;
        watch.folder_time = Some(folder_time);

        let present: BTreeSet<_> = draft.scan.files.iter().map(|f| (f.rel.clone(), f.fingerprint.inode)).collect();
        let before = watch.known.len();
        watch.known.retain(|file| present.contains(file));
        let mut changed = watch.known.len() != before;

        let names: BTreeSet<&str> = present.iter().map(|(rel, _)| rel.as_str()).collect();
        let now = Instant::now();
        let mut waiting = HashMap::new();
        let mut ready = Vec::new();
        for item in draft.sort_candidates()? {
            let file = &item.file;
            if watch.known.contains(&(file.rel.clone(), file.fingerprint.inode)) {
                continue;
            }
            let unfinished = is_unfinished(&file.rel, file.fingerprint.size, &names);
            let since = match watch.waiting.get(&file.rel) {
                Some((seen, since)) if !unfinished && seen.same_metadata(&file.fingerprint) => *since,
                _ => now,
            };
            if !unfinished && now - since >= watch.settle && watch.waiting.contains_key(&file.rel) {
                ready.push(item);
            } else {
                waiting.insert(file.rel.clone(), (file.fingerprint.clone(), since));
            }
        }
        watch.waiting = waiting;

        // A file that Sorta moved before and that is back was put back by the user.
        if !ready.is_empty() {
            let records = self.records(Some(&watch.root))?;
            let moved: BTreeSet<(&str, u64)> = records
                .iter()
                .flat_map(|record| &record.operations)
                .filter(|op| op.kind == Kind::Move)
                .map(|op| (op.source.as_str(), op.fingerprint.inode))
                .collect();
            ready.retain(|item| {
                let returned = moved.contains(&(item.file.rel.as_str(), item.file.fingerprint.inode));
                if returned {
                    watch.known.insert((item.file.rel.clone(), item.file.fingerprint.inode));
                    changed = true;
                }
                !returned
            });
        }
        if changed {
            watch.save()?;
        }
        if ready.is_empty() {
            return Ok(None);
        }
        draft.name_candidates(&mut ready, &self.details, job)?;
        draft.add(ready, job)?;
        let plan = draft.finish()?;
        if plan.operations.is_empty() {
            return Ok(None);
        }
        debug_assert!(plan.operations.iter().all(|op| paths::parent(&op.source).is_none()));
        self.apply(&plan, None, job).map(Some)
    }
}

impl Watch {
    fn save(&self) -> Result<()> {
        let data = serde_json::to_vec(&self.known).map_err(|e| Error::new("save_failed", e.to_string()))?;
        write_atomic(&self.saved, &data).map_err(|e| Error::io(&self.saved, &e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    struct Setup {
        _dir: tempfile::TempDir,
        root: PathBuf,
        sorta: Sorta,
        watch: Watch,
    }

    fn setup() -> Setup {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("inbox");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("old.pdf"), "old").unwrap();
        let sorta = Sorta::new(dir.path().join("data"));
        let mut watch = sorta.watch(&root).unwrap();
        watch.settle = Duration::ZERO;
        Setup { _dir: dir, root, sorta, watch }
    }

    impl Setup {
        fn look(&mut self) -> usize {
            let record = self.sorta.sort_arrivals(&mut self.watch, &Job::default()).unwrap();
            record.map_or(0, |record| record.operations.len())
        }
    }

    #[test]
    fn a_new_file_moves_once_it_stops_changing_and_old_files_stay() {
        let mut t = setup();
        assert_eq!(t.look(), 0);
        fs::write(t.root.join("new.pdf"), "ne").unwrap();
        assert_eq!(t.look(), 0, "it was only seen once");
        fs::write(t.root.join("new.pdf"), "new, longer").unwrap();
        t.watch.settle = Duration::from_millis(30);
        assert_eq!(t.look(), 0, "it changed");
        std::thread::sleep(Duration::from_millis(40));
        assert_eq!(t.look(), 1);
        assert!(t.root.join("Documents/new.pdf").exists());
        assert!(t.root.join("old.pdf").exists());
    }

    #[test]
    fn a_new_file_gets_the_name_its_rule_wants() {
        let mut t = setup();
        let rules = "rules:\n  - {folder: Bills, keywords: [.pdf], clean: true, rename: 'Bill {number}'}";
        t.sorta.save_config(&t.sorta.global_config_path(), rules).unwrap();
        for (i, name) in ["acme (1).pdf", "zed.pdf"].iter().enumerate() {
            fs::write(t.root.join(name), name).unwrap();
            assert_eq!(t.look() + t.look(), 1);
            let new = t.root.join(format!("Bills/Bill 00{}.pdf", i + 1));
            assert_eq!(fs::read_to_string(new).unwrap(), *name);
        }
        let record = t.sorta.records(None).unwrap().remove(0);
        t.sorta.apply(&t.sorta.undo_plan(&record.id).unwrap(), None, &Job::default()).unwrap();
        assert_eq!(t.look() + t.look(), 0, "it was put back");
        assert!(t.root.join("zed.pdf").exists());
    }

    #[test]
    fn unfinished_downloads_wait() {
        let mut t = setup();
        // Firefox reserves the final name with an empty file.
        fs::write(t.root.join("film.mp4"), "").unwrap();
        fs::write(t.root.join("film.mp4.part"), "half").unwrap();
        fs::write(t.root.join("song.mp3"), "").unwrap();
        for _ in 0..3 {
            assert_eq!(t.look(), 0);
        }
        fs::rename(t.root.join("film.mp4.part"), t.root.join("film.mp4")).unwrap();
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("Videos/film.mp4").exists());
        assert!(t.root.join("song.mp3").exists());
    }

    #[test]
    fn a_file_the_user_puts_back_stays_put() {
        let mut t = setup();
        fs::write(t.root.join("a.pdf"), "a").unwrap();
        fs::write(t.root.join("b.pdf"), "b").unwrap();
        assert_eq!(t.look() + t.look(), 2);
        let record = t.sorta.records(None).unwrap().remove(0);
        fs::rename(t.root.join("Documents/b.pdf"), t.root.join("b.pdf")).unwrap();
        let undo = t.sorta.undo_plan(&record.id).unwrap();
        t.sorta.apply(&undo, None, &Job::default()).unwrap();
        assert!(t.root.join("a.pdf").exists());
        for _ in 0..3 {
            assert_eq!(t.look(), 0);
        }
        assert!(t.root.join("a.pdf").exists() && t.root.join("b.pdf").exists());
    }

    #[test]
    fn files_that_arrive_while_nothing_runs_are_found_later() {
        let mut t = setup();
        fs::write(t.root.join("late.pdf"), "late").unwrap();
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.settle = Duration::ZERO;
        assert_eq!(t.look() + t.look(), 1);
        assert!(t.root.join("old.pdf").exists());

        t.sorta.stop_watching(&t.root);
        fs::write(t.root.join("later.pdf"), "later").unwrap();
        t.watch = t.sorta.watch(&t.root).unwrap();
        t.watch.settle = Duration::ZERO;
        assert_eq!(t.look() + t.look(), 0, "watching started again after it arrived");
    }
}
