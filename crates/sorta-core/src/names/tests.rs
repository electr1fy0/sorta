use std::fs::{self, File};
use std::time::{Duration, SystemTime};

use super::*;
use crate::{Plan, Request, Sorta};

struct Bench {
    _dir: tempfile::TempDir,
    root: std::path::PathBuf,
    sorta: Sorta,
}

impl Bench {
    fn new(names: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Trip");
        fs::create_dir(&root).unwrap();
        let bench = Bench { root, sorta: Sorta::new(dir.path().join("data")), _dir: dir };
        for name in names {
            bench.write(name, name.as_bytes(), "2026-05-04T12:00:00Z");
        }
        bench
    }

    fn write(&self, name: &str, data: &[u8], changed: &str) {
        let path = self.root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, data).unwrap();
        let changed =
            SystemTime::UNIX_EPOCH + Duration::from_secs(changed.parse::<Timestamp>().unwrap().as_second() as u64);
        File::options().write(true).open(&path).unwrap().set_modified(changed).unwrap();
    }

    fn plan(&self, recipe: &Recipe) -> Plan {
        let request = Request { root: self.root.clone(), ..Default::default() };
        self.sorta.plan_rename(&request, recipe, &Job::default()).unwrap()
    }

    /// Renames, checks that doing it again changes nothing, and returns the names.
    fn rename(&self, recipe: &Recipe) -> Vec<String> {
        let plan = self.plan(recipe);
        if !plan.operations.is_empty() {
            self.sorta.apply(&plan, None, &Job::default()).unwrap();
        }
        let again = self.plan(recipe);
        assert!(again.operations.is_empty(), "again: {:?}", again.operations);
        self.names()
    }

    fn names(&self) -> Vec<String> {
        let files = fs::read_dir(&self.root).unwrap().map(|entry| entry.unwrap());
        let files = files.filter(|entry| entry.path().is_file());
        let mut names: Vec<_> = files.map(|entry| entry.file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }
}

fn pattern(text: &str) -> Recipe {
    Recipe { pattern: Some(Pattern::parse(text).unwrap()), ..Default::default() }
}

#[test]
fn endings_are_kept() {
    for (name, want) in [
        ("a.pdf", ("a", ".pdf")),
        ("a.b.tar.gz", ("a.b", ".tar.gz")),
        (".tar.gz", (".tar", ".gz")),
        ("backup.7z.001", ("backup.7z", ".001")),
        ("Screenshot at 09.14", ("Screenshot at 09.14", "")),
        ("Dr. Who", ("Dr. Who", "")),
        ("README", ("README", "")),
        (".env", (".env", "")),
    ] {
        assert_eq!(split(name), want);
    }
}

#[test]
fn a_date_goes_in_front_once() {
    let bench =
        Bench::new(&["notes.txt", "Bill 12-24-2025.pdf", "2026-01-02.txt", "Screenshot 2026-01-03 at 09.14.png"]);
    let names = bench.rename(&pattern("{date} {name}"));
    let want = ["2025-12-24 Bill.pdf", "2026-01-02.txt", "2026-01-03 Screenshot 09.14.png", "2026-05-04 notes.txt"];
    assert_eq!(names, want);
}

#[test]
fn numbers_count_on_and_follow_the_order() {
    let bench = Bench::new(&["IMG_10.jpg", "IMG_9.jpg", "IMG_9.mov"]);
    let goa = pattern("Goa {number}");
    assert_eq!(bench.rename(&goa), ["Goa 001.jpg", "Goa 001.mov", "Goa 002.jpg"]);
    assert_eq!(fs::read_to_string(bench.root.join("Goa 001.jpg")).unwrap(), "IMG_9.jpg");
    bench.write("Beach.jpg", b"", "2020-01-01T12:00:00Z");
    assert_eq!(bench.rename(&goa), ["Goa 001.jpg", "Goa 001.mov", "Goa 002.jpg", "Goa 003.jpg"]);

    let bench = Bench::new(&["Invoice 2026.pdf"]);
    assert_eq!(bench.rename(&pattern("{name} {number:2}")), ["Invoice 2026 01.pdf"], "a year is not a number");
}

#[test]
fn files_with_the_same_new_name_are_told_apart() {
    let bench = Bench::new(&["a.txt", "b.txt", "c.txt", "d.pdf"]);
    let recipe = pattern("{date}");
    let want = ["2026-05-04 2.txt", "2026-05-04 3.txt", "2026-05-04.pdf", "2026-05-04.txt"];
    assert_eq!(bench.rename(&recipe), want);
    bench.write("earlier.txt", b"", "2026-05-04T09:00:00Z");
    let plan = bench.plan(&recipe);
    assert_eq!(plan.operations.len(), 1, "files that are named already keep their names");
    assert_eq!(plan.operations[0].destination, "2026-05-04 4.txt");
}

#[test]
fn details_come_from_inside_the_file() {
    let bench = Bench::new(&["notes.txt"]);
    bench.write("IMG_1.jpg", &details::samples::photo("2026:12:22 23:14:05"), "2026-12-30T12:00:00Z");
    bench.write("IMG_2.jpg", b"no details", "2026-12-30T12:00:00Z");
    bench.write("x.mp3", &details::samples::song("Asha", "Dawn"), "2026-12-30T12:00:00Z");
    bench.write("x.pdf", &details::samples::pdf("Lease", "D:20260309101500"), "2026-12-30T12:00:00Z");
    let photos = Recipe { files: Some(FileType::Photos), ..pattern("{date} {place|name}") };
    let names = bench.rename(&photos);
    assert_eq!(names, ["2026-12-22 Panjim.jpg", "2026-12-30 IMG_2.jpg", "notes.txt", "x.mp3", "x.pdf"]);

    let plan = bench.plan(&pattern("{track} {artist} - {title} ({year})"));
    assert_eq!(plan.operations.len(), 1);
    assert_eq!(plan.operations[0].destination, "07 Asha - Dawn (1999).mp3");
    assert_eq!(plan.skipped.len(), 4);
    assert!(plan.skipped[0].reason.contains("track number"), "{:?}", plan.skipped);

    let documents = Recipe { files: Some(FileType::Documents), ..pattern("{year}-{month} {title|name}") };
    let names = bench.rename(&documents);
    assert!(names.contains(&"2026-03 Lease.pdf".into()) && names.contains(&"2026-05 notes.txt".into()), "{names:?}");
}

#[test]
fn a_rule_can_name_the_files_it_moves() {
    let rules = "rules:
  - {folder: Bills, keywords: [invoice], clean: true, rename: '{year}-{month} {name} {number:2}'}
  - {folder: Songs, keywords: [.mp3], rename: '{artist} - {title}'}";
    let bench = Bench::new(&["Acme invoice (1).pdf", "Bills/2026-01 Zed invoice 07.pdf", "nameless.mp3"]);
    bench.write("x.mp3", &details::samples::song("Asha", "Dawn"), "2026-12-30T12:00:00Z");
    let request = |max_depth| Request {
        root: bench.root.clone(),
        rules: crate::Rules::Text(rules.into()),
        max_depth,
        ..Default::default()
    };
    let plan = bench.sorta.plan_sort(&request(0), &Job::default()).unwrap();
    let to: Vec<_> = plan.operations.iter().map(|op| &*op.destination).collect();
    // The number follows the one that is there, and a song without details keeps its name.
    assert_eq!(to, ["Bills/2026-05 Acme invoice 08.pdf", "Songs/nameless.mp3", "Songs/Asha - Dawn.mp3"]);
    bench.sorta.apply(&plan, None, &Job::default()).unwrap();
    let again = bench.sorta.plan_sort(&request(usize::MAX), &Job::default()).unwrap();
    assert!(again.operations.is_empty(), "{:?}", again.operations);
    let undo = bench.sorta.undo_plan(&bench.sorta.records(None).unwrap()[0].id).unwrap();
    bench.sorta.apply(&undo, None, &Job::default()).unwrap();
    assert_eq!(bench.names(), ["Acme invoice (1).pdf", "nameless.mp3", "x.mp3"]);
}

#[test]
fn steps_work_together() {
    let bench = Bench::new(&["Beach Day copy.txt", "Beach Day (1).txt", "ok.txt"]);
    let replace = Some(Replace { find: "beach".into(), with: "$1 Sea".into(), regex: false });
    let recipe = Recipe { clean: true, replace, case: Some(Case::Kebab), ..pattern("{folder} {name}") };
    assert_eq!(bench.rename(&recipe), ["trip-$1-sea-day-2.txt", "trip-$1-sea-day.txt", "trip-ok.txt"]);

    let bench = Bench::new(&["S01E02 pilot.txt"]);
    let replace = Some(Replace { find: r"S(\d+)E(\d+)".into(), with: "${1}x$2".into(), regex: true });
    assert_eq!(bench.rename(&Recipe { replace, ..Default::default() }), ["01x02 pilot.txt"]);

    let replace = Some(Replace { find: "(".into(), with: String::new(), regex: true });
    let request = Request { root: bench.root.clone(), ..Default::default() };
    let error = bench.sorta.plan_rename(&request, &Recipe { replace, ..Default::default() }, &Job::default());
    assert_eq!(error.unwrap_err().code, "invalid_regex");
}

#[test]
fn text_with_accents_is_replaced_however_a_name_writes_it() {
    let replace = |find: &str| Replace { find: find.into(), with: "Zoe".into(), regex: false };
    for (find, name) in [("Zoë", "Zoe\u{308} 1.txt"), ("Zoe\u{308}", "ZOË 1.txt")] {
        let found = replace(find).finder().unwrap().unwrap().find(name);
        assert_eq!(found.len(), 1, "{find} {name}");
        assert_eq!(&name[found[0].end..], " 1.txt");
    }
}

#[test]
fn cleaning_never_merges_two_files() {
    let bench = Bench::new(&["beach.jpg", "beach (1).jpg", "lamp copy.jpg"]);
    let recipe = Recipe { clean: true, ..Default::default() };
    assert_eq!(bench.plan(&recipe).skipped.len(), 1);
    assert_eq!(bench.rename(&recipe), ["beach (1).jpg", "beach.jpg", "lamp.jpg"]);
}

#[test]
fn a_typed_name_wins_and_others_make_room() {
    let bench = Bench::new(&["a.txt", "b.txt", "c.txt"]);
    let typed = [("b.txt", "Goa 001.txt"), ("c.txt", ".hidden")].map(|(a, b)| (a.to_owned(), b.to_owned()));
    let request = Request { root: bench.root.clone(), names: typed.into(), ..Default::default() };
    let plan = bench.sorta.plan_rename(&request, &pattern("Goa {number}"), &Job::default()).unwrap();
    let to: Vec<_> = plan.operations.iter().map(|op| (&*op.source, &*op.destination)).collect();
    assert_eq!(to, [("a.txt", "Goa 002.txt"), ("b.txt", "Goa 001.txt")]);
    assert!(plan.skipped[0].reason.contains("hide"));
}

#[test]
fn names_that_no_system_allows_are_refused() {
    let bench = Bench::new(&["a.txt", "b.txt"]);
    let replace = |with: &str| Recipe {
        replace: Some(Replace { find: "a".into(), with: with.into(), regex: false }),
        ..Default::default()
    };
    for with in ["", "../x", ".", "x/y", &"long".repeat(80)] {
        let plan = bench.plan(&replace(with));
        assert_eq!((plan.operations.len(), plan.skipped.len()), (0, 1), "{with}");
    }
}

#[test]
fn a_plan_says_which_files_keep_their_names() {
    let bench = Bench::new(&["trip.HEIC", "trip.MOV", "b.txt", "beach.jpg", "a/beach.jpg", "a/c.txt"]);
    let replace = Some(Replace { find: "beach".into(), with: "Sea".into(), regex: false });
    let request = Request { root: bench.root.clone(), max_depth: 9, ..Default::default() };
    let plan = |replace| {
        let recipe = Recipe { replace, ..Default::default() };
        bench.sorta.plan_rename(&request, &recipe, &Job::default()).unwrap()
    };
    // Also the video that belongs to a photo.
    assert_eq!(plan(replace).unmatched, ["a/c.txt", "b.txt", "trip.HEIC", "trip.MOV"]);
    let replace = Some(Replace { find: "trip".into(), with: "Goa".into(), regex: false });
    assert_eq!(plan(replace).unmatched, ["a/beach.jpg", "a/c.txt", "b.txt", "beach.jpg"]);
}

#[test]
fn a_name_with_little_in_it_is_done_after_one_time() {
    let bench = Bench::new(&["_draft.txt", "  lead.md"]);
    assert_eq!(bench.rename(&pattern("{date}_{name}")), ["2026-05-04_draft.txt", "2026-05-04_lead.md"]);
    // Nothing is left of a name that was only a date.
    let bench = Bench::new(&["22-12-2026.jpg", "beach.jpg"]);
    let recipe = pattern("{date}_{number:2}_{name}");
    assert_eq!(bench.rename(&recipe), ["2026-05-04_01_beach.jpg", "2026-12-22_02.jpg"]);
    // The folder has a space in front.
    let bench = Bench::new(&[" Goa/beach.jpg"]);
    let request = Request { root: bench.root.join(" Goa"), ..Default::default() };
    for _ in 0..2 {
        let plan = bench.sorta.plan_rename(&request, &pattern("{folder} - {name}"), &Job::default()).unwrap();
        if !plan.operations.is_empty() {
            bench.sorta.apply(&plan, None, &Job::default()).unwrap();
        }
        assert!(bench.root.join(" Goa/Goa - beach.jpg").is_file());
    }
    // A name of digits is still a name where nothing says that the pattern made it.
    let bench = Bench::new(&["042.jpg"]);
    assert_eq!(bench.rename(&pattern("{name} {number}")), ["042 001.jpg"]);
}

#[cfg(target_os = "linux")]
#[test]
fn a_name_that_differs_only_in_case_from_one_that_stays() {
    // `docs` is taken, so `Docs` gets a number or stays, and everything else gets its name.
    let bench = Bench::new(&["Docs", "docs", "My File.txt"]);
    let plan = bench.plan(&Recipe { case: Some(Case::Snake), ..Default::default() });
    bench.sorta.apply(&plan, None, &Job::default()).unwrap();
    let names = bench.names();
    assert!(names.contains(&"my_file.txt".to_owned()) && names.contains(&"docs".to_owned()), "{names:?}");
    assert_eq!(names.len(), 3);
}

#[test]
fn a_letter_keeps_its_accent_when_another_is_replaced() {
    let replace = Replace { find: "e".into(), with: "a".into(), regex: false };
    let finder = replace.finder().unwrap().unwrap();
    assert_eq!(finder.find("Rene\u{301}.txt"), vec![1..2]);
}

#[test]
fn a_name_longer_than_a_disk_takes_is_shortened() {
    let recipe = Recipe {
        pattern: Some(Pattern::parse(&format!("{} {{name}}", "क".repeat(260))).unwrap()),
        ..Recipe::default()
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.txt");
    fs::write(&path, "a").unwrap();
    let fingerprint = (&crate::platform::stat(&path).unwrap()).into();
    let file = crate::scan::FoundFile { rel: "a.txt".into(), path, fingerprint, folder: None };
    let cache = crate::names::details::Cache::default();
    let wish = [Wish { file: &file, folder: None }];
    let names = name_files(dir.path(), &recipe, &wish, &BTreeMap::new(), &cache, &crate::Job::default()).unwrap();
    let name = names[0].clone().unwrap().unwrap();
    let letters = if cfg!(any(windows, target_os = "macos")) { 251 } else { 83 };
    assert_eq!(name, format!("{}.txt", "क".repeat(letters)));
}
