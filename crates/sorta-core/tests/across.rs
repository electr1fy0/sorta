//! The same files in several folders.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use sorta_core::{Across, Job, Plan, Request, Rules, Sorta, own};

struct Bench {
    _dir: tempfile::TempDir,
    sorta: Sorta,
    roots: Vec<PathBuf>,
}

impl Bench {
    /// Folders with these files, as path and content.
    fn new(folders: &[(&str, &[(&str, &str)])]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dunce::canonicalize(dir.path()).unwrap();
        let roots = folders
            .iter()
            .map(|(folder, files)| {
                let root = base.join(folder);
                fs::create_dir_all(&root).unwrap();
                for (path, content) in *files {
                    let path = root.join(path);
                    fs::create_dir_all(path.parent().unwrap()).unwrap();
                    fs::write(path, content).unwrap();
                }
                root
            })
            .collect();
        Bench { sorta: Sorta::new(base.join("data")), roots, _dir: dir }
    }

    fn across(&self) -> Across {
        self.sorta.copies_across(&self.roots, true, &Job::default()).unwrap()
    }

    /// The plan of each folder that moves every file into `Same`, cut down to the copies.
    fn plans(&self, keep: Option<usize>) -> Vec<Plan> {
        let across = self.across();
        let names: Vec<String> = self.roots.iter().map(|root| root.to_str().unwrap().to_owned()).collect();
        (0..self.roots.len())
            .map(|at| {
                let files = files_in(&self.roots[at]);
                let moves: BTreeMap<String, String> =
                    files.into_iter().map(|file| (file.clone(), format!("Same/{file}"))).collect();
                let request = Request {
                    root: self.roots[at].clone(),
                    rules: Rules::Text("rules: []".into()),
                    ..Request::default()
                };
                let mut plan = self.sorta.plan_moves(&request, &moves, &Job::default()).unwrap();
                own(&names, at, &mut plan);
                across.pick(at, &mut plan, keep, &BTreeMap::new());
                plan
            })
            .collect()
    }
}

fn files_in(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![root.to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap().flatten() {
            match entry.path() {
                path if path.is_dir() && entry.file_name() != ".sorta" => folders.push(path),
                path if path.is_file() => {
                    found.push(path.strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"));
                }
                _ => {}
            }
        }
    }
    found.sort();
    found
}

/// Each change with whether it is picked without asking.
fn changes(plans: &[Plan]) -> Vec<Vec<(&str, bool)>> {
    plans.iter().map(|plan| plan.operations.iter().map(|op| (op.source.as_str(), !op.optional)).collect()).collect()
}

fn picked(plan: &Plan) -> HashSet<String> {
    plan.operations.iter().filter(|op| !op.optional).map(|op| op.id.clone()).collect()
}

fn two() -> Bench {
    Bench::new(&[
        ("Downloads", &[("tax.pdf", "tax"), ("cat.jpg", "cat"), ("cat copy.jpg", "cat"), ("only.txt", "one")]),
        ("Documents", &[("tax.pdf", "tax")]),
    ])
}

#[test]
fn a_copy_in_another_folder_is_never_picked_by_itself() {
    let bench = two();
    let plans = bench.plans(None);
    let all = changes(&plans);
    // In one folder, the extra copy is picked as on the folder's page.
    assert!(all[0].contains(&("cat copy.jpg", true)));
    let taxes: Vec<_> = all.iter().flatten().filter(|(file, _)| *file == "tax.pdf").collect();
    assert_eq!(taxes.len(), 1, "one of the two stays out of the plans");
    assert!(!taxes[0].1);
    assert!(!all.iter().flatten().any(|(file, _)| *file == "only.txt"));
}

#[test]
fn naming_a_folder_picks_the_copies_elsewhere() {
    let bench = two();
    for (keep, other) in [(0, 1), (1, 0)] {
        let plans = bench.plans(Some(keep));
        let all = changes(&plans);
        assert!(all[other].contains(&("tax.pdf", true)), "{all:?}");
        assert!(!all[keep].iter().any(|(file, _)| *file == "tax.pdf"));
    }
}

#[test]
fn applying_needs_the_kept_file_to_be_there_still() {
    let bench = two();
    let plans = bench.plans(Some(1));
    let tax =
        |plan: &Plan| plan.operations.iter().filter(|op| op.source == "tax.pdf").map(|op| op.id.clone()).collect();
    let ids: HashSet<String> = tax(&plans[0]);
    fs::write(bench.roots[1].join("tax.pdf"), "changed").unwrap();
    let error = bench.sorta.apply_in_batch(&plans[0], &ids, "b", &Job::default()).unwrap_err();
    assert_eq!(&*error.code, "stale_plan");
    assert!(bench.roots[0].join("tax.pdf").is_file());
}

#[test]
fn each_folder_has_a_record_and_the_batch_ties_them() {
    let bench = two();
    let plans = bench.plans(Some(1));
    let records: Vec<_> = plans
        .iter()
        .filter(|plan| !picked(plan).is_empty())
        .map(|plan| bench.sorta.apply_in_batch(plan, &picked(plan), "b1", &Job::default()).unwrap())
        .collect();
    assert_eq!(records.len(), 1, "Documents keeps its own");
    assert_eq!(records[0].batch.as_deref(), Some("b1"));
    assert!(bench.roots[0].join("Same/tax.pdf").is_file());
    assert!(bench.roots[1].join("tax.pdf").is_file());
    let kept = bench.sorta.records(None).unwrap();
    assert_eq!(kept[0].batch.as_deref(), Some("b1"));
}

#[test]
fn a_file_in_folders_inside_each_other_counts_once() {
    let mut bench = Bench::new(&[("Home", &[("Downloads/a.pdf", "a")])]);
    bench.roots.push(bench.roots[0].join("Downloads"));
    assert!(bench.across().groups.is_empty());
}

#[test]
fn a_folder_that_is_not_there_is_named() {
    let mut bench = two();
    bench.roots.insert(0, bench.roots[0].join("gone"));
    let across = bench.across();
    assert_eq!(across.left_out.len(), 1);
    assert_eq!(across.groups.len(), 2);
    // Folders keep their place in the list that was asked about.
    assert!(across.groups.iter().flat_map(|same| &same.members).all(|one| one.root > 0));
}

#[test]
fn files_with_one_name_from_several_folders_all_arrive() {
    let bench = Bench::new(&[
        ("in", &[("a.pdf", "1"), ("b.pdf", "x"), ("film.mp4", "f"), ("film.srt", "s")]),
        ("desk", &[("a.pdf", "2"), ("b.pdf", "y"), ("film.mp4", "g"), ("film.en.srt", "t")]),
        ("third", &[("a.pdf", "3")]),
        ("out", &[("a.pdf", "0")]),
    ]);
    let out = bench.roots[3].to_str().unwrap().replace('\\', "/");
    let rules = format!("rules:\n  - {{folder: '{out}', keywords: [.pdf, .mp4]}}\n");
    let job = Job::default();
    let plan = |root: &PathBuf| {
        let request = Request { root: root.clone(), rules: Rules::Text(rules.clone()), ..Request::default() };
        bench.sorta.plan_sort(&request, &job).unwrap()
    };
    let mut plans: Vec<Plan> = bench.roots[..3].iter().map(plan).collect();
    sorta_core::apart(&mut plans);
    for plan in &plans {
        let ids: HashSet<String> = plan.operations.iter().map(|op| op.id.clone()).collect();
        let record = bench.sorta.apply_in_batch(plan, &ids, "batch", &job).unwrap();
        assert_eq!((record.operations.len(), record.skipped.len()), (plan.operations.len(), 0), "{:?}", record.skipped);
    }
    let names = files_in(&bench.roots[3]);
    let films = ["film 2.en.srt", "film 2.mp4", "film.mp4", "film.srt"];
    assert!(films.iter().all(|film| names.iter().any(|name| name == film)), "{names:?}");
    assert_eq!(names.iter().filter(|name| name.to_lowercase().starts_with('a')).count(), 4, "{names:?}");
    assert!(names.iter().any(|name| name == "a 4.pdf"), "{names:?}");
}
