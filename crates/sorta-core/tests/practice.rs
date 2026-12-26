//! The made-up files to practice on live inside Sorta's own folder, which otherwise can't be opened.

use std::fs;

use sorta_core::{Job, Request, Sorta};

#[test]
fn only_the_practice_folder_opens_inside_sortas_own() {
    let dir = tempfile::tempdir().unwrap();
    let home = dunce::canonicalize(dir.path()).unwrap().join(".sorta");
    let (practice, folder) = Sorta::for_practice(&home.join("practice"));
    let other = home.join("practice/other");
    for path in [&folder, &folder.join("inside"), &other] {
        fs::create_dir_all(path).unwrap();
    }
    let open = |sorta: &Sorta, root: &std::path::Path| {
        let request = Request { root: root.to_owned(), ..Request::default() };
        sorta.plan_sort(&request, &Job::default()).map(|_| ()).map_err(|e| e.to_string())
    };
    assert_eq!(open(&practice, &folder), Ok(()));
    for root in [&home, &home.join("practice"), &folder.join("inside"), &other] {
        assert!(open(&practice, root).is_err(), "{}", root.display());
    }
    // And only to the one that practices.
    assert!(open(&Sorta::new(home.join("data")), &folder).is_err());
}
