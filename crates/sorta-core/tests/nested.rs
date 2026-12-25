//! A folder with rules of its own, inside another one that is sorted.

use std::fs;
use std::path::PathBuf;

use sorta_core::{Job, Plan, Request, Rules, Sorta};

const DEEP: &str = "rules: [{folder: Text, keywords: [.txt], subfolders: true}]";

struct Bench {
    _dir: tempfile::TempDir,
    sorta: Sorta,
    root: PathBuf,
}

/// An outer folder whose rule takes files from subfolders too, with `Mine`, which has its own rules, and `plain`,
/// which doesn't.
fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let base = dunce::canonicalize(dir.path()).unwrap();
    let root = base.join("outer");
    for file in ["top.txt", "plain/in.txt", "Mine/kept.txt", "Mine/copy.txt", "Mine/more/deep.txt"] {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "the same words").unwrap();
    }
    let sorta = Sorta::new(base.join("data"));
    sorta.give_own_rules(&root, &Rules::Text(DEEP.into())).unwrap();
    sorta.give_own_rules(&root.join("Mine"), &Rules::Text("rules: []".into())).unwrap();
    Bench { _dir: dir, sorta, root }
}

impl Bench {
    fn request(&self) -> Request {
        Request { root: self.root.clone(), rules: Rules::Automatic, ..Request::default() }
    }
}

fn sources(plan: &Plan) -> Vec<&str> {
    let mut sources: Vec<&str> = plan.operations.iter().map(|op| op.source.as_str()).collect();
    sources.sort_unstable();
    sources
}

fn says_why(plan: &Plan) -> bool {
    plan.skipped.iter().any(|skipped| skipped.path == "Mine" && skipped.reason == "it has its own rules")
}

#[test]
fn sorting_the_folder_around_it_leaves_it_alone_and_says_so() {
    let bench = bench();
    let plan = bench.sorta.plan_sort(&bench.request(), &Job::default()).unwrap();
    assert_eq!(sources(&plan), ["plain/in.txt", "top.txt"]);
    assert!(says_why(&plan), "{:?}", plan.skipped);

    let all_deep = Request { max_depth: usize::MAX, ..bench.request() };
    let plan = bench.sorta.plan_sort(&all_deep, &Job::default()).unwrap();
    assert_eq!(sources(&plan), ["plain/in.txt", "top.txt"]);
    assert!(says_why(&plan));
}

#[test]
fn sorting_it_still_takes_its_own_files() {
    let bench = bench();
    let request = Request { root: bench.root.join("Mine"), rules: Rules::Text(DEEP.into()), ..Request::default() };
    let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
    assert_eq!(sources(&plan), ["copy.txt", "kept.txt", "more/deep.txt"]);
}

#[test]
fn extra_copies_in_it_are_not_taken() {
    let bench = bench();
    let deep = Request { max_depth: usize::MAX, ..bench.request() };
    let plan = bench.sorta.plan_duplicates(&deep, &Job::default()).unwrap();
    assert!(sources(&plan).iter().all(|file| !file.starts_with("Mine/")), "{:?}", sources(&plan));
}

#[test]
fn asking_why_names_the_folder() {
    let bench = bench();
    let why = bench.sorta.explain_ignore(&bench.root, "Mine/kept.txt", &Rules::Automatic).unwrap().unwrap();
    assert_eq!((why.pattern.as_str(), why.source.as_str()), ("Mine", "a folder with its own rules"));
    assert!(bench.sorta.explain_ignore(&bench.root, "plain/in.txt", &Rules::Automatic).unwrap().is_none());
}

/// Rules that can't be written into a folder are kept with Sorta. A folder that holds such a folder stays.
#[test]
fn rules_kept_outside_the_folder_count_too() {
    let bench = bench();
    let inner = bench.root.join("plain/Inner");
    fs::create_dir_all(&inner).unwrap();
    fs::write(inner.join("x.txt"), "x").unwrap();
    // A file is in the way of the folder that the rules would go into.
    fs::write(inner.join(".sorta"), "").unwrap();
    bench.sorta.give_own_rules(&inner, &Rules::Text("rules: []".into())).unwrap();

    let plan = bench.sorta.plan_sort(&bench.request(), &Job::default()).unwrap();
    assert_eq!(sources(&plan), ["plain/in.txt", "top.txt"]);

    let folders = "rules: [{folder: Old, folders: true, keywords: [plain]}]";
    let request = Request { rules: Rules::Text(folders.into()), ..bench.request() };
    let plan = bench.sorta.plan_sort(&request, &Job::default()).unwrap();
    assert_eq!(sources(&plan), Vec::<&str>::new(), "{:?}", plan.skipped);
}

#[cfg(unix)]
#[test]
fn a_folder_that_cannot_be_opened_is_named() {
    use std::os::unix::fs::PermissionsExt;

    let bench = bench();
    let shut = bench.root.join("plain");
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
    // Root can open everything.
    if fs::read_dir(&shut).is_err() {
        let plan = bench.sorta.plan_sort(&bench.request(), &Job::default()).unwrap();
        assert_eq!(sources(&plan), ["top.txt"]);
        let said = plan.skipped.iter().find(|skipped| skipped.path == "plain").map(|skipped| &skipped.reason);
        assert!(said.is_some_and(|reason| reason.starts_with("cannot open this folder")), "{:?}", plan.skipped);
    }
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
}
