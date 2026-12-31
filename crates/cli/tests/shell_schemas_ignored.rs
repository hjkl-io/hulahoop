//! Guards the ignore rule for the schema folder of the app shell. `tauri-build`
//! writes that folder on every build, from the Tauri version in use, so a
//! tracked copy goes stale on each Tauri update. The iOS project beside it is
//! tracked on purpose (docs/IOS.md), so the rule must not reach it.
//!
//! The rules alone are asked, never the index: jj does not keep git's index up
//! to date, so what git lists as tracked can be out of date in a jj checkout.

use std::path::Path;
use std::process::Command;

const SHELL: &str = "apps/desktop/src-tauri";

/// Whether the repository's own ignore rules cover `relative`, a path in the
/// shell's folder that need not exist.
fn ignored(relative: &str) -> bool {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let path = format!("{SHELL}/{relative}");
    let out = Command::new("git")
        .current_dir(root)
        // A person's global ignore file must not decide the answer.
        .args(["-c", "core.excludesFile=/dev/null"])
        .args(["check-ignore", "--quiet", "--no-index", &path])
        .output()
        .expect("run git");
    match out.status.code() {
        Some(0) => true,
        Some(1) => false,
        _ => panic!(
            "git check-ignore {path}: {}",
            String::from_utf8_lossy(&out.stderr)
        ),
    }
}

#[test]
fn any_file_tauri_build_writes_to_the_schema_folder_is_ignored() {
    // A made-up name: each target writes files of its own there.
    assert!(
        ignored("gen/schemas/any-target.json"),
        "{SHELL}/.gitignore must ignore the whole `gen/schemas/` folder: \
         tauri-build writes it on every build"
    );
}

#[test]
fn the_ios_project_and_hand_written_capabilities_are_not_ignored() {
    for kept in ["gen/apple/project.yml", "capabilities/any.json"] {
        assert!(!ignored(kept), "{SHELL}/{kept} must stay tracked");
    }
}
