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
fn a_rule_that_stays_has_to_rename() {
    for rule in ["{stay: true, keywords: [a]}", "{stay: true, keywords: [a], replace: '(', replace_regex: true}"] {
        let text = format!("rules:\n  - {rule}\n  - {{folder: B, keywords: [b]}}\n");
        let config = Config::parse(&text).unwrap();
        assert_eq!((config.rules.len(), config.warnings.len()), (1, 1), "{rule}");
    }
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
