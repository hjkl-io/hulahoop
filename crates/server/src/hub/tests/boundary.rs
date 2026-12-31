//! GitHub's own module is named only by itself and by the files listed here.
//! Everything else reaches a hub through `crate::hub`.

use std::fs;
use std::path::{Component, Path, PathBuf};

/// The files that may name GitHub's module, under `src/`: its declaration,
/// the registry of hubs and GitHub's own setup.
const ALLOWED: [&str; 9] = [
    "lib.rs",
    "hub/registry.rs",
    "engine.rs",
    "engine/connectors/github.rs",
    "engine/connectors/connections.rs",
    "engine/connectors/setting.rs",
    "engine/notes.rs",
    "tenancy.rs",
    "gql/query/setup.rs",
];

/// The folder whose own files, not those in folders below it, may name it too:
/// releases are not part of the hub traits.
const ALLOWED_FOLDER: &str = "release_drafts";

/// What a file that names GitHub's module holds.
const NAMES: [&str; 2] = ["crate::github", "github::"];

fn src() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

/// Every `.rs` file below `folder`, as a path under `root`.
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
    found.sort();
    found
}

/// Whether `file` is held to the boundary: not GitHub's own, not a test and
/// not on the list.
fn is_held(file: &Path) -> bool {
    let githubs_own = file == Path::new("github.rs") || file.starts_with("github");
    let test = file
        .components()
        .any(|part| part == Component::Normal("tests".as_ref()));
    let allowed = ALLOWED.iter().any(|allowed| file == Path::new(allowed))
        || file.parent() == Some(Path::new(ALLOWED_FOLDER));
    !githubs_own && !test && !allowed
}

#[test]
fn only_the_listed_files_name_githubs_module() {
    let src = src();
    let held: Vec<PathBuf> = sources(&src, &src)
        .into_iter()
        .filter(|file| is_held(file))
        .collect();
    for part in ["pulls", "finish", "api", "engine/runner_api"] {
        assert!(
            held.iter().any(|file| file.starts_with(part)),
            "no file under {part}/ was read"
        );
    }

    let crossing: Vec<&PathBuf> = held
        .iter()
        .filter(|file| {
            let source = fs::read_to_string(src.join(file)).unwrap();
            NAMES.iter().any(|name| source.contains(name))
        })
        .collect();

    assert!(
        crossing.is_empty(),
        "these files name GitHub's module; go through `crate::hub`: {crossing:#?}"
    );
}

#[test]
fn every_listed_file_exists() {
    let src = src();
    let gone: Vec<&str> = ALLOWED
        .into_iter()
        .filter(|file| !src.join(file).is_file())
        .collect();
    assert!(gone.is_empty(), "listed but gone: {gone:?}");
    assert!(
        src.join(ALLOWED_FOLDER).is_dir(),
        "{ALLOWED_FOLDER}/ is gone"
    );
}
