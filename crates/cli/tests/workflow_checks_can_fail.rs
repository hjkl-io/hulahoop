//! Guards that a check in a workflow step or a script can fail. Steps run as
//! `bash -e`, and `-e` never exits on a command whose status is inverted with
//! `!`, so a line such as `! ldd … | grep -q …` passes whatever it finds.
//! Nothing in CI runs actionlint, so this is what keeps the shape out.

use std::path::{Path, PathBuf};
use std::{env, fs};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn repo_file(path: &str) -> String {
    fs::read_to_string(root().join(path)).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// Every file in `dir` (relative to the repository root) whose name ends in
/// one of `suffixes`, as its repository path.
fn files_in(dir: &str, suffixes: &[&str]) -> Vec<String> {
    let entries = fs::read_dir(root().join(dir)).unwrap_or_else(|e| panic!("list {dir}: {e}"));
    let mut found: Vec<String> = entries
        .map(|entry| entry.unwrap_or_else(|e| panic!("list {dir}: {e}")))
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| suffixes.iter().any(|s| name.ends_with(s)))
        .map(|name| format!("{dir}/{name}"))
        .collect();
    found.sort();
    found
}

#[test]
fn no_workflow_or_script_line_is_a_command_inverted_with_bang() {
    let mut files = files_in(".github/workflows", &[".yml", ".yaml"]);
    assert!(!files.is_empty(), "found no workflows in .github/workflows");
    files.extend(files_in("scripts", &[".sh"]));

    let inverted: Vec<String> = files
        .iter()
        .flat_map(|path| {
            repo_file(path)
                .lines()
                .enumerate()
                .filter(|(_, line)| line.trim_start().starts_with("! "))
                .map(|(i, line)| format!("{path}:{}: {}", i + 1, line.trim()))
                .collect::<Vec<_>>()
        })
        .collect();

    assert!(
        inverted.is_empty(),
        "these lines invert a command with `!`, which `bash -e` never exits on; \
         write `if <command>; then echo <why> >&2; exit 1; fi` instead:\n{}",
        inverted.join("\n")
    );
}

#[test]
fn the_nix_store_link_checks_are_still_there() {
    let ldd = "if ldd /tmp/pack/hulahoop | grep -q '/nix/store/'; then";
    let otool = "if otool -L \"$bin\" | grep -q \"/nix/store/\"; then";
    let rpath = "if otool -l \"$APP\"/Contents/MacOS/hulahoop-desktop \
                 | grep -A2 LC_RPATH | grep -q \"/nix/store/\"; then";

    let ci = repo_file(".github/workflows/ci.yml");
    assert!(
        ci.contains(ldd),
        "ci.yml checks the packed binary with {ldd:?}"
    );

    let release = repo_file(".github/workflows/release.yml");
    for check in [ldd, otool, rpath] {
        assert!(
            release.contains(check),
            "release.yml checks the shipped binaries with {check:?}"
        );
    }
}
