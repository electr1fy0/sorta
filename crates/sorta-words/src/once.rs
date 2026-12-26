//! What typed words would do to the files of several folders. Nothing moves here.

use std::collections::HashSet;
use std::path::PathBuf;

use sorta_core::config::Rule;
use sorta_core::{Error, Job, Plan, Request, Result, Rules, Sorta, own};

/// What would happen in each folder.
#[derive(Default)]
pub struct Planned {
    pub plans: Vec<Plan>,
    /// The folders that couldn't be looked at, and why. They don't keep the others from being sorted.
    pub failed: Vec<(PathBuf, Error)>,
}

/// The folders with their real paths. One that is listed twice, through a link, is there once.
pub fn roots(folders: impl Iterator<Item = PathBuf>) -> Vec<(PathBuf, String)> {
    let mut seen = HashSet::new();
    let real = folders.map(|path| {
        let real = dunce::canonicalize(&path).unwrap_or_else(|_| path.clone());
        (path, real.to_string_lossy().into_owned())
    });
    real.filter(|(_, root)| seen.insert(root.clone())).collect()
}

/// Plans the rule for each of `folders`. Those of the sidebar, `saved`, keep their files to themselves, also when they
/// aren't looked in. `anyway` goes ahead in a project or an app. It only fails when the job is cancelled.
pub fn plan_once(
    sorta: &Sorta,
    rule: &Rule,
    folders: &[PathBuf],
    saved: &[PathBuf],
    anyway: bool,
    job: &Job,
) -> Result<Planned> {
    let names: Vec<String> = roots(folders.iter().chain(saved).cloned()).into_iter().map(|(_, root)| root).collect();
    let mut planned = Planned::default();
    for (at, (root, _)) in roots(folders.iter().cloned()).into_iter().enumerate() {
        let request = Request { root: root.clone(), anyway, ..Request::default() };
        let result = sorta
            .config(Some(&root), &Rules::Automatic)
            .and_then(|document| sorta.plan_once(&request, rule, &document.config, job));
        match result {
            Ok(mut plan) => {
                // A folder inside another one keeps its files to itself.
                own(&names, at, &mut plan);
                planned.plans.push(plan);
            }
            Err(e) if e.code == "cancelled" => return Err(e),
            Err(e) => planned.failed.push((root, e)),
        }
    }
    Ok(planned)
}
