//! What rules can ask for and do, from the text of a rules file to the files on disk.

use std::path::Path;

use sorta_core::config::Config;
use sorta_core::{Job, Request, Rules, Sorta};
use tempfile::TempDir;

struct Bench {
    data: TempDir,
    files: TempDir,
}

impl Bench {
    fn new(names: &[&str]) -> Self {
        let bench = Bench { data: tempfile::tempdir().unwrap(), files: tempfile::tempdir().unwrap() };
        for name in names {
            let path = bench.files.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("this is {name}")).unwrap();
        }
        bench
    }

    fn sorta(&self) -> Sorta {
        Sorta::new(self.data.path())
    }

    fn request(&self, rules: &str) -> Request {
        Request { root: self.files.path().into(), rules: Rules::Text(rules.into()), ..Request::default() }
    }

    /// Where these rules want the files.
    fn plan(&self, rules: &str) -> Vec<String> {
        let plan = self.sorta().plan_sort(&self.request(rules), &Job::default()).unwrap();
        // Not every computer can read pictures, and there are none.
        assert!(plan.warnings.iter().all(|warning| warning.contains("Tesseract")), "{:?}", plan.warnings);
        plan.operations.iter().map(|op| format!("{} > {}", op.source, op.destination)).collect()
    }

    fn sort(&self, rules: &str) -> usize {
        let plan = self.sorta().plan_sort(&self.request(rules), &Job::default()).unwrap();
        let count = plan.operations.len();
        if count > 0 {
            self.sorta().apply(&plan, None, &Job::default()).unwrap();
        }
        count
    }

    fn has(&self, name: &str) -> bool {
        Path::new(self.files.path()).join(name).is_file()
    }
}

#[test]
fn every_part_of_a_rule_is_written_and_read_again() {
    let text = "top_rule_wins: true

rules:
  - folder: Bills
    all_of:
      - [invoice, bill]
      - [\"!.zip\"]
    fit: any
    older_than: [7 days, not(30 days)]
    larger_than: 1 MB
    from: [bank.com, \"not(shop.com)\"]
    text: [total, \"not(draft)\"]
    extra_copy: true
    subfolders: true
    clean: true
    replace: IMG_
    replace_with: \"\"
    case: title

  - stay: true
    keywords: [scan]
    older_than: \"not(2 days)\"
    replace: \"(\\\\d+)\"
    replace_with: \"$1x\"
    replace_regex: true
";
    let config = Config::parse(text).unwrap();
    assert_eq!(config.warnings, Vec::<String>::new());
    let again = Config::parse(&config.to_yaml()).unwrap();
    assert_eq!(again.warnings, Vec::<String>::new());
    assert_eq!(format!("{:?}", config.rules), format!("{:?}", again.rules));
    assert_eq!(config.rules[0].only_if.not_from, ["shop.com"]);
    assert_eq!(config.rules[0].only_if.newer_than.unwrap().to_string(), "30 days");
    assert!(config.rules[1].stay && config.rules[1].place() == "Same folder");
}

#[test]
fn one_condition_can_be_enough() {
    let bench = Bench::new(&["invoice.txt", "photo.jpg", "notes.txt", "draft.md"]);
    let rule = |rest: &str| format!("rules:\n  - folder: Out\n{rest}");
    let both = "    all_of: [[invoice], [.jpg]]\n";
    assert_eq!(bench.plan(&rule(both)).len(), 0);
    assert_eq!(
        bench.plan(&rule(&format!("{both}    fit: any\n"))),
        ["invoice.txt > Out/invoice.txt", "photo.jpg > Out/photo.jpg"]
    );
    // What the text says counts as well.
    let text = "    keywords: [invoice]\n    text: [\"this is notes\"]\n    fit: any\n";
    assert_eq!(bench.plan(&rule(text)).len(), 2);
    // Neither of two types is one condition, or every file would fit.
    let not = "    all_of: [[\"!.txt\"], [\"!.md\"], [invoice]]\n    fit: any\n";
    assert_eq!(bench.plan(&rule(not)), ["invoice.txt > Out/invoice.txt", "photo.jpg > Out/photo.jpg"]);
}

#[test]
fn conditions_can_leave_files_out() {
    let bench = Bench::new(&["a.txt", "b.txt"]);
    let rule = |rest: &str| format!("rules:\n  - folder: Out\n    keywords: [.txt]\n    {rest}\n");
    assert_eq!(bench.plan(&rule("text: [\"not(this is a.txt)\"]")), ["b.txt > Out/b.txt"]);
    assert_eq!(bench.plan(&rule("from: [\"not(example.com)\"]")).len(), 2);
    assert_eq!(bench.plan(&rule("older_than: not(1 day)")).len(), 2);
    assert_eq!(bench.plan(&rule("older_than: 1 day")).len(), 0);
}

#[test]
fn a_rule_can_only_rename() {
    let bench = Bench::new(&["IMG_1.jpg", "IMG_2.jpg", "Report copy.pdf", "other.txt"]);
    let rules = "top_rule_wins: true
rules:
  - {stay: true, keywords: [.jpg], replace: IMG, replace_with: Goa IMG}
  - {stay: true, keywords: [.pdf], clean: true}
  - {folder: Texts, keywords: [.txt]}
";
    assert_eq!(bench.sort(rules), 4);
    assert!(bench.has("Goa IMG_1.jpg") && bench.has("Goa IMG_2.jpg") && bench.has("Report.pdf"));
    assert!(bench.has("Texts/other.txt"));
    // The new name still has the text that was replaced, and must not grow every time.
    assert_eq!(bench.sort(rules), 0);

    let dated = "rules:\n  - {stay: true, keywords: [.pdf], rename: '{date} {name}'}\n";
    assert_eq!((bench.sort(dated), bench.sort(dated)), (1, 0));
}

#[test]
fn a_name_of_several_words_still_gets_the_parts_of_a_rule() {
    let bench = Bench::new(&["beach (1).jpg", "IMG_2041.jpg", "sea.jpg", "2026-12-01 hill.jpg"]);
    let rename = |name: &str| format!("rules:\n  - {{stay: true, keywords: [.jpg], rename: '{name}'}}\n");
    assert_eq!(bench.sort(&rename("{date} {name}")), 3, "one has a date already");
    assert_eq!(bench.sort(&rename("{date} {name}")), 0);
    assert_eq!(bench.sort(&rename("{place|name} {number:2}")), 4);
    assert_eq!(bench.sort(&rename("{place|name} {number:2}")), 0, "the numbers stay");
    assert_eq!(bench.sort(&rename("{name} paid")), 4);
    assert_eq!(bench.sort(&rename("{name} paid")), 0);
}

#[test]
fn a_rule_can_leave_files_alone() {
    let bench = Bench::new(&["new.pdf", "keep.pdf", "photo.jpg", "Old/keep-me.pdf", "Old/b.txt"]);
    let rules =
        "top_rule_wins: true\nrules:\n  - {stay: true, keywords: [keep]}\n  - {folder: Papers, keywords: [.pdf]}";
    assert_eq!(bench.plan(rules), ["new.pdf > Papers/new.pdf"]);
    let plan = bench.sorta().plan_sort(&bench.request(rules), &Job::default()).unwrap();
    assert!(plan.skipped.iter().any(|skipped| skipped.path == "keep.pdf" && skipped.reason.contains("leaves")));
    assert!(!plan.unmatched.contains(&"keep.pdf".to_owned()), "a rule did want it");
    let config = Config::parse(rules).unwrap();
    assert!(config.rules[0].leaves() && config.warnings.is_empty(), "{:?}", config.warnings);
    assert!(Config::parse(&config.to_yaml()).unwrap().rules[0].leaves());
    // Lower down it takes nothing that a rule above already has.
    let below =
        "top_rule_wins: true\nrules:\n  - {folder: Papers, keywords: [.pdf]}\n  - {stay: true, keywords: [keep]}";
    assert_eq!(bench.plan(below).len(), 2);
}

#[test]
fn a_folder_with_a_file_that_is_left_alone_stays_too() {
    let bench = Bench::new(&["Old/keep-me.pdf", "Old/b.txt", "Other/c.txt", "Mine/d.txt"]);
    let rules = "top_rule_wins: true\nrules:\n  - {stay: true, keywords: [keep], subfolders: true}\n  \
                 - {stay: true, fit: folders, keywords: [Mine]}\n  - {folder: Folders, fit: folders, catch_all: true}";
    assert_eq!(bench.plan(rules), ["Other > Folders/Other"]);
}

#[test]
fn only_a_rule_that_asks_looks_into_subfolders() {
    let bench = Bench::new(&["a.pdf", "Old/b.pdf", "Old/deep/c.pdf", "Old/d.txt", "Papers/e.pdf", "Notes/invoice.pdf"]);
    let flat = "rules:\n  - {folder: Papers, keywords: [.pdf]}\n";
    assert_eq!(bench.plan(flat), ["a.pdf > Papers/a.pdf"]);
    let rules = "top_rule_wins: true
rules:
  - {folder: Invoices, keywords: [invoice]}
  - {folder: Papers, keywords: [.pdf], subfolders: true}
  - {folder: Texts, keywords: [.txt]}
";
    // The rule above would take the invoice, and it doesn't look there.
    let moves = ["Old/b.pdf > Papers/b.pdf", "Old/deep/c.pdf > Papers/c.pdf", "a.pdf > Papers/a.pdf"];
    assert_eq!(bench.plan(rules), moves);
    assert_eq!((bench.sort(rules), bench.sort(rules)), (3, 0));
}

#[test]
fn trying_a_rule_says_what_is_settled_and_what_another_rule_takes() {
    let bench = Bench::new(&["invoice.pdf", "a.pdf", "Papers/b.pdf", "Elsewhere/c.pdf", "x.txt"]);
    let config = Config::parse(
        "top_rule_wins: true\nrules:\n  - {folder: Invoices, keywords: [invoice]}\n  - {folder: P, keywords: [.pdf]}\n",
    )
    .unwrap();
    let rule = Config::parse("rules:\n  - {folder: Papers, keywords: [.pdf]}\n").unwrap().rules.remove(0);
    let request = Request { root: bench.files.path().into(), ..Request::default() };
    let trying = |above| bench.sorta().try_rule(&request, &rule, &config, above, &Job::default()).unwrap();
    let first = trying(0);
    assert_eq!(first.plan.operations.len(), 2);
    assert_eq!(first.settled, ["Elsewhere/c.pdf", "Papers/b.pdf"]);
    assert_eq!(first.taken, []);
    assert_eq!(trying(1).taken, [("invoice.pdf".to_owned(), 0)]);
    bench.sorta().apply(&first.plan, None, &Job::default()).unwrap();
    assert!(bench.has("Papers/a.pdf") && bench.has("Papers/invoice.pdf"));
}

#[test]
fn a_word_can_have_its_place_in_a_name() {
    use sorta_core::config::{Matcher, Place};
    let bench = Bench::new(&["invoice may.pdf", "my invoice.pdf", "Invoice.pdf", "a+b (1).pdf"]);
    let found = |place, word: &str| {
        let matcher = Matcher::at(place, word).unwrap();
        assert_eq!(matcher.placed(), Some((place, word.to_owned())));
        let rule = sorta_core::config::Rule { folder: "Out".into(), words: vec![vec![matcher]], ..Default::default() };
        let text = Config { rules: vec![rule], ..Config::default() }.to_yaml();
        let read = Config::parse(&text).unwrap();
        assert_eq!(read.rules[0].words[0][0].placed(), Some((place, word.to_owned())), "{text}");
        bench.plan(&text).iter().map(|line| line.split(" > ").next().unwrap().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(found(Place::Start, "invoice"), ["Invoice.pdf", "invoice may.pdf"]);
    assert_eq!(found(Place::End, "invoice"), ["Invoice.pdf", "my invoice.pdf"]);
    assert_eq!(found(Place::Whole, "INVOICE"), ["Invoice.pdf"]);
    assert_eq!(found(Place::Whole, "a+b (1)"), ["a+b (1).pdf"]);
    assert_eq!(found(Place::End, ".pdf").len(), 4);
}

#[test]
fn the_parts_of_a_map_or_an_archive_stay_together() {
    let bench = Bench::new(&["roads.shp", "roads.prj", "rivers.shp", "rivers.prj", "film.rar", "film.r00"]);
    for name in ["rivers.prj", "roads.prj"] {
        std::fs::write(bench.files.path().join(name), "the same map projection").unwrap();
    }
    let rules = "rules:\n  - {trash: true, extra_copy: true}";
    assert_eq!(bench.plan(rules), Vec::<String>::new());
    let rules = "rules:\n  - {folder: Archives, keywords: [.rar]}";
    assert_eq!(bench.plan(rules), ["film.r00 > Archives/film.r00", "film.rar > Archives/film.rar"]);
}

#[test]
fn identical_files_are_picked_unless_that_is_normal_there() {
    let groups: [&[&str]; 8] = [
        &["walk_0001.png", "walk_0002.png"],
        &["config.dev.json", "config.prod.json"],
        &["LICENSE", "COPYING"],
        &["App.iconset/icon_16x16@2x.png", "App.iconset/icon_32x32.png"],
        &["rent-january.pdf", "rent-february.pdf"],
        &["a.pdf", "a (1).pdf", "a 2.pdf"],
        &["b (1).json", "b (2).json"],
        &["holiday.jpg", "beach.jpg"],
    ];
    let bench = Bench::new(&groups.concat());
    for (same, group) in groups.iter().enumerate() {
        for name in *group {
            std::fs::write(bench.files.path().join(name), format!("group {same}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
    let rules = "rules:\n  - {trash: true, extra_copy: true, subfolders: true}";
    let mut picked = bench.plan(rules);
    picked.sort();
    let picked: Vec<_> = picked.iter().map(|line| line.split(" > ").next().unwrap()).collect();
    assert_eq!(picked, ["a (1).pdf", "a 2.pdf", "b (2).json", "beach.jpg", "rent-february.pdf"]);
}

#[test]
fn nothing_goes_where_it_would_run_or_be_trusted() {
    let bench = Bench::new(&["key.pub", "hook.sh", "sub/a.txt"]);
    let rules = "rules:\n  - {folder: '~/.ssh', keywords: [.pub]}\n  - {folder: x/.git/hooks, keywords: [.sh]}";
    let plan = bench.sorta().plan_sort(&bench.request(rules), &Job::default()).unwrap();
    assert!(plan.operations.is_empty(), "{:?}", plan.operations);
    assert!(plan.skipped.iter().filter(|skipped| skipped.reason.contains("runs or trusts")).count() == 2);
    // Also by hand, one file at a time, and as a copy.
    let moves = [("key.pub".to_owned(), "x/.git/key.pub".to_owned())].into();
    let plan = bench.sorta().plan_moves(&bench.request(rules), &moves, &Job::default()).unwrap();
    assert!(plan.operations.is_empty() && !plan.skipped.is_empty());
    let copies = "rules:\n  - {folder: Out, copy_to: '~/.config/autostart', keywords: [.sh]}";
    assert_eq!(bench.plan(copies), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn a_link_does_not_lead_where_nothing_may_go() {
    let bench = Bench::new(&["a.txt"]);
    let elsewhere = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(elsewhere.path().join("x/.git/hooks")).unwrap();
    std::os::unix::fs::symlink(elsewhere.path().join("x/.git/hooks"), elsewhere.path().join("plain")).unwrap();
    let to = elsewhere.path().join("plain");
    let rules = format!("rules:\n  - {{folder: '{}', keywords: [.txt]}}", to.display());
    assert_eq!(bench.plan(&rules), Vec::<String>::new());
}

#[test]
fn settings_and_keys_cannot_be_sorted() {
    let bench = Bench::new(&[".ssh-like/x", "repo/.git/hooks/a.sh"]);
    let request = |folder: &str| Request { root: bench.files.path().join(folder), ..Request::default() };
    let error = bench.sorta().plan_sort(&request("repo/.git/hooks"), &Job::default()).unwrap_err();
    assert_eq!(error.code, "system_folder", "{error}");
}

#[test]
fn looking_into_subfolders_leaves_projects_and_sorted_folders_alone() {
    let bench = Bench::new(&[
        "a.pdf",
        "Trip/b.pdf",
        "papers/taxes/c.pdf",
        "Bills/d.pdf",
        "Years/2025/old/e.pdf",
        "site/.git/HEAD",
        "site/f.pdf",
        ".hidden/g.pdf",
    ]);
    let rules = "top_rule_wins: true
rules:
  - {folder: Papers, keywords: [.pdf], subfolders: true}
  - {folder: Bills, keywords: [bill]}
  - {folder: 'Years/{year}', keywords: [year], priority: -1}
";
    assert_eq!(bench.plan(rules), ["Trip/b.pdf > Papers/b.pdf", "a.pdf > Papers/a.pdf"]);
}

/// Files with this content in each group, the oldest first.
fn copies(groups: &[&[&str]]) -> Bench {
    let bench = Bench::new(&[]);
    for (i, group) in groups.iter().enumerate() {
        for name in *group {
            let path = bench.files.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, format!("content {i}")).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
    }
    bench
}

const TRASH_COPIES: &str = "top_rule_wins: true
rules:
  - {trash: true, extra_copy: true, subfolders: true}
  - {folder: Papers, keywords: [.pdf]}
";

#[test]
fn a_rule_can_ask_for_extra_copies() {
    let bench =
        copies(&[&["a.pdf", "a copy.pdf", "Trip/a (1).pdf", "Papers/a 2.pdf"], &["b.pdf"], &["c.txt", "c (1).txt"]]);
    let away = |rules: &str| -> Vec<String> { bench.plan(rules).iter().map(|l| l.replace(" > ", ">")).collect() };
    let gone = away(TRASH_COPIES);
    let kept = ["a.pdf>Papers/a.pdf", "b.pdf>Papers/b.pdf"];
    // `Papers/a 2.pdf` is alone in its folder and isn't named like a copy, so it may be there on purpose.
    assert_eq!(gone.len(), 5, "{gone:?}");
    assert!(kept.iter().all(|line| gone.contains(&(*line).to_owned())), "{gone:?}");
    // Without subfolders, only files next to each other count.
    let flat = away(&TRASH_COPIES.replace(", subfolders: true", ""));
    assert!(!flat.iter().any(|line| line.starts_with("Trip") || line.starts_with("Papers")), "{flat:?}");
    assert_eq!(flat.len(), 4);
    // Together with something else.
    assert_eq!(away("rules:\n  - {folder: Old, keywords: [.txt], extra_copy: true}\n"), ["c (1).txt>Old/c (1).txt"]);
    assert_eq!(
        bench.sorta().config(None, &Rules::Text(TRASH_COPIES.into())).unwrap().config.rules[0].only_if.describe(),
        ["that are extra copies"]
    );
}

#[test]
fn extra_copies_that_were_set_aside_stay_there() {
    let rules = "rules:\n  - {folder: Extra, extra_copy: true, subfolders: true}\n";
    let bench = copies(&[&["a.pdf", "a copy.pdf", "a copy 2.pdf"]]);
    // Keep another one than Sorta would, so that the one set aside looks more like the original.
    let plan = bench.sorta().plan_sort(&bench.request(rules), &Job::default()).unwrap();
    let keepers = [(plan.duplicate_groups[0].id.clone(), "a copy 2.pdf".to_owned())].into();
    let request = Request { keepers, ..bench.request(rules) };
    let plan = bench.sorta().plan_sort(&request, &Job::default()).unwrap();
    let record = bench.sorta().apply(&plan, None, &Job::default()).unwrap();
    assert!(bench.has("a copy 2.pdf") && bench.has("Extra/a.pdf") && bench.has("Extra/a copy.pdf"));
    assert_eq!(bench.sort(rules), 0, "it isn't the copy of its own copy");
    let undo = bench.sorta().undo_plan(&record.id).unwrap();
    bench.sorta().apply(&undo, None, &Job::default()).unwrap();
    assert!(bench.has("a.pdf") && bench.has("a copy.pdf") && bench.has("a copy 2.pdf"));
}

#[test]
fn rules_never_remove_the_last_copy() {
    // The one to keep goes to the Trash because of another rule, so the copy stays.
    let bench = copies(&[&["old.pdf", "new.pdf"]]);
    let rules = "top_rule_wins: true
rules:
  - {trash: true, keywords: [old]}
  - {trash: true, extra_copy: true, subfolders: true}
";
    let plan = bench.sorta().plan_sort(&bench.request(rules), &Job::default()).unwrap();
    let going: Vec<_> = plan.operations.iter().map(|op| op.source.as_str()).collect();
    assert_eq!(going, ["old.pdf"]);
    assert_eq!(plan.skipped[0].path, "new.pdf");

    // The one to keep changes after the list was made.
    let bench = copies(&[&["a.txt", "a copy.txt"]]);
    let plan = bench.sorta().plan_sort(&bench.request(TRASH_COPIES), &Job::default()).unwrap();
    assert_eq!(plan.operations.len(), 1);
    std::fs::write(bench.files.path().join("a.txt"), "content 9").unwrap();
    assert!(bench.sorta().apply(&plan, None, &Job::default()).is_err());
    assert!(bench.has("a copy.txt"));
}

#[test]
fn what_belongs_with_a_copy_only_goes_if_it_is_one_too() {
    let bench = copies(&[&["x.jpg", "x copy.jpg"], &["x copy.xmp"]]);
    let plan = bench.sorta().plan_sort(&bench.request(TRASH_COPIES), &Job::default()).unwrap();
    let going: Vec<_> = plan.operations.iter().map(|op| op.source.as_str()).collect();
    assert_eq!(going, ["x copy.jpg"]);
}

#[test]
fn one_file_can_get_a_name_by_hand() {
    let bench = Bench::new(&["report copy.pdf", "b.pdf", "c copy.pdf"]);
    let rules = "rules:\n  - {stay: true, clean: true, catch_all: true}\n";
    let names = [("b.pdf", "Bills.pdf"), ("c copy.pdf", "a/b.pdf")].map(|(old, new)| (old.to_owned(), new.to_owned()));
    let request = Request { names: names.into(), ..bench.request(rules) };
    let plan = bench.sorta().plan_sort(&request, &Job::default()).unwrap();
    let new: Vec<_> = plan.operations.iter().map(|op| op.destination.as_str()).collect();
    assert_eq!(new, ["Bills.pdf", "report.pdf"]);
    assert_eq!(plan.skipped[0].path, "c copy.pdf");
}

#[test]
fn a_rule_for_everything_leaves_unfinished_downloads_and_locks_alone() {
    let kept = [
        "film.mp4.crdownload",
        "app.dmg.opdownload",
        "game.iso.!qB",
        "linux.iso",
        "linux.iso.aria2",
        "season/one.mkv",
        "season.aria2",
        "~$report.docx",
        "report.docx~",
        "plan.dwl",
        "inside/song.mp3.ytdl",
    ];
    let bench = Bench::new(&[&kept[..], &["report.docx"]].concat());
    // Rules of its own, without a list of files to leave alone.
    let everything = "rules:\n  - folder: All\n    keywords: ['*']\n    subfolders: true\n";

    assert_eq!(bench.sort(everything), 1);
    assert!(bench.has("All/report.docx"));
    for name in kept {
        assert!(bench.has(name), "{name}");
    }
}

#[test]
fn only_clear_extra_copies_are_picked_and_a_copied_folder_is_named() {
    // Each list has files with the same content.
    let bench = copies(&[
        &["Review/a.pdf", "Review - Copy/a.pdf"],
        &["Review/shots/b.png", "Review - Copy/shots/b.png"],
        // The same file that two folders need.
        &["maven/one/LICENSE.txt", "maven/two/LICENSE.txt"],
        // Only in the copy, so its folder's name says nothing about it.
        &["Review - Copy/logo.svg", "site/logo.svg"],
        &["report.pdf", "report (1).pdf"],
        &["site/c.jpg", "site/d.jpg"],
    ]);
    std::fs::write(bench.files.path().join("Review/notes.txt"), "the first").unwrap();
    std::fs::write(bench.files.path().join("Review - Copy/notes.txt"), "the second, changed").unwrap();
    let sorta = bench.sorta();
    let request =
        Request { max_depth: usize::MAX, ..bench.request("rules:\n  - {folder: Out, keywords: [nothing]}\n") };
    let plan = sorta.plan_duplicates(&request, &Job::default()).unwrap();
    let picked = |optional| {
        let mut files: Vec<_> =
            plan.operations.iter().filter(|op| op.optional == optional).map(|op| op.source.as_str()).collect();
        files.sort_unstable();
        files
    };
    assert_eq!(picked(false), ["Review - Copy/a.pdf", "Review - Copy/shots/b.png", "report (1).pdf", "site/d.jpg"]);
    // Which of two equals stays depends on their dates.
    assert_eq!(picked(true).len(), 2, "{:?}", picked(true));
    assert_eq!(plan.summary, "Set aside 4 files");
    let [copy] = &plan.folder_copies[..] else { panic!("{:?}", plan.folder_copies) };
    assert_eq!((copy.folder.as_str(), copy.original.as_str()), ("Review - Copy", "Review"));
    assert_eq!(copy.files, ["Review - Copy/a.pdf", "Review - Copy/shots/b.png"]);
    assert_eq!(copy.differ, ["Review - Copy/logo.svg", "Review - Copy/notes.txt"]);

    // A rule that runs by itself takes the same ones.
    let rules = "rules:\n  - {folder: Extra, extra_copy: true, subfolders: true}\n";
    assert_eq!(bench.plan(rules).len(), 4);

    std::fs::write(bench.files.path().join("Review - Copy/shots/.DS_Store"), "x").unwrap();
    let record = sorta.apply(&plan, None, &Job::default()).unwrap();
    assert_eq!(record.operations.len(), 4);
    // What held only copies is gone, and what still holds something isn't.
    assert!(!bench.files.path().join("Review - Copy/shots").exists());
    assert!(bench.has("Review - Copy/notes.txt") && bench.has("maven/two/LICENSE.txt"));
    let undo = sorta.undo_plan(&record.id).unwrap();
    sorta.apply(&undo, None, &Job::default()).unwrap();
    assert!(bench.has("Review - Copy/shots/b.png"));
}

#[test]
fn a_final_version_keeps_its_name_when_the_plain_one_is_taken() {
    let rules = "rules:\n  - {folder: Docs, clean: true, keywords: [.docx]}\n";
    let bench = Bench::new(&["thesis.docx", "thesis final.docx", "essay final.docx"]);
    let mut planned = bench.plan(rules);
    planned.sort();
    let want = [
        "essay final.docx > Docs/essay.docx",
        "thesis final.docx > Docs/thesis final.docx",
        "thesis.docx > Docs/thesis.docx",
    ];
    assert_eq!(planned, want);
}

#[test]
fn files_that_another_file_points_at_stay_with_it() {
    let bench = Bench::new(&["song.mp3", "other.mp3", "cat.jpg", "film.mkv", "film.nfo", "film-poster.jpg"]);
    let write = |name: &str, text: &str| std::fs::write(bench.files.path().join(name), text).unwrap();
    write("mix.m3u", "#EXTM3U\nsong.mp3\n");
    write("page.html", "<img src=\"cat.jpg\"> <a href=\"https://example.com/other.mp3\">x</a>");
    let rules = "rules:\n  - {folder: Sorted, catch_all: true}\n";
    let mut planned = bench.plan(rules);
    planned.sort();
    let want = [
        "film-poster.jpg > Sorted/film-poster.jpg",
        "film.mkv > Sorted/film.mkv",
        "film.nfo > Sorted/film.nfo",
        "other.mp3 > Sorted/other.mp3",
    ];
    assert_eq!(planned, want);
}

#[cfg(unix)]
#[test]
fn what_a_link_leads_to_stays_where_it_is() {
    let bench = Bench::new(&["report.pdf", "other.pdf"]);
    std::os::unix::fs::symlink("report.pdf", bench.files.path().join("latest")).unwrap();
    let rules = "rules:\n  - {folder: Docs, keywords: [.pdf]}\n";
    assert_eq!(bench.plan(rules), ["other.pdf > Docs/other.pdf"]);
}

#[test]
fn why_says_what_sorting_would_say_about_a_linked_file() {
    let bench = Bench::new(&["song.mp3"]);
    std::fs::write(bench.files.path().join("mix.m3u"), "song.mp3\n").unwrap();
    let config = sorta_core::config::Config::parse("rules:\n  - {folder: Music, keywords: [.mp3]}\n").unwrap();
    let trial = bench.sorta().try_rules(bench.files.path(), &bench.files.path().join("song.mp3"), &config).unwrap();
    assert!(trial.place.is_none() && trial.blocked.is_some_and(|why| why.contains("mix.m3u")));
}

#[test]
fn a_move_to_a_tilde_is_refused() {
    let bench = Bench::new(&["a.txt"]);
    let moves = std::collections::BTreeMap::from([("a.txt".to_owned(), "~/.ssh/a.txt".to_owned())]);
    let request = Request { root: bench.files.path().into(), ..Request::default() };
    let error = bench.sorta().plan_moves(&request, &moves, &Job::default()).unwrap_err();
    assert_eq!(error.code, "invalid_path", "{error}");
}
