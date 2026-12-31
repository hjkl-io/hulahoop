//! What is GitHub's stays in `exec/github/`: everything else in the runner
//! reaches a hub through `exec/hub.rs`, and GitHub's folder holds nothing
//! that is the same for every hub.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// What only code that talks to GitHub holds.
const GITHUBS: [&str; 4] = ["github_api(", "github.com", "vnd.github", "x-access-token"];

/// What every hub shares, so GitHub's folder does not hold it.
const SHARED: [&str; 5] = [
    "host_hub(",
    "fn job_",
    "fn host_repository",
    "fn push_commit",
    "fn push_keeping_published",
];

/// The files that do a hub's work without knowing which hub it is.
const HUB_CALLERS: [&str; 4] = [
    "exec/hub.rs",
    "exec/pull_jobs.rs",
    "exec/push.rs",
    "exec/mirror.rs",
];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` file below `folder` that is not a test, as a path under `root`.
fn sources(root: &Path, folder: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(sources(root, &path));
        } else if path.extension().is_some_and(|end| end == "rs") {
            found.push(path.strip_prefix(root).unwrap().to_path_buf());
        }
    }
    found.retain(|file| !is_test(file));
    found.sort();
    found
}

fn is_test(file: &Path) -> bool {
    file.components()
        .any(|part| part == Component::Normal("tests".as_ref()))
}

fn is_githubs(file: &Path) -> bool {
    file == Path::new("exec/github.rs") || file.starts_with("exec/github")
}

/// Each of `files` that holds one of `words`, with the word.
fn holding(files: &[PathBuf], words: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for file in files {
        let source = fs::read_to_string(src().join(file)).unwrap();
        for word in words.iter().filter(|word| source.contains(**word)) {
            found.push(format!("{}: {word}", file.display()));
        }
    }
    found
}

#[test]
fn only_githubs_folder_talks_to_github() {
    let (_, held): (Vec<PathBuf>, Vec<PathBuf>) = sources(&src(), &src())
        .into_iter()
        .partition(|file| is_githubs(file));
    for caller in HUB_CALLERS {
        assert!(
            held.iter().any(|file| file == Path::new(caller)),
            "{caller} was not read"
        );
    }

    let crossing = holding(&held, &GITHUBS);

    assert!(
        crossing.is_empty(),
        "GitHub's own, outside exec/github/; go through `HostHub`: {crossing:#?}"
    );
}

#[test]
fn githubs_folder_holds_nothing_every_hub_shares() {
    let (githubs, _): (Vec<PathBuf>, Vec<PathBuf>) = sources(&src(), &src())
        .into_iter()
        .partition(|file| is_githubs(file));
    assert!(!githubs.is_empty(), "exec/github/ was not read");

    let shared = holding(&githubs, &SHARED);

    assert!(
        shared.is_empty(),
        "shared by every hub, inside exec/github/: {shared:#?}"
    );
}
