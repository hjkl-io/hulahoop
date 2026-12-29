//! Seatbelt, the macOS sandbox: the profile `sandbox-exec` reads.

use super::profile::{system_set, Profile};
use super::text;
use std::path::{Path, PathBuf};

/// Seatbelt's profile: everything is allowed except file writes, which are
/// re-allowed for the write set, and reads of the places a person's files live,
/// which are re-allowed for the read set. A later rule beats an earlier one.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn seatbelt_profile(profile: &Profile) -> String {
    let quote = |path: &Path| {
        format!(
            "\"{}\"",
            text(path).replace('\\', "\\\\").replace('"', "\\\"")
        )
    };
    let subpaths = |paths: &[&PathBuf]| {
        paths
            .iter()
            .map(|path| format!("(subpath {})", quote(path)))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let hidden = [
        "/Users",
        "/Volumes",
        "/private/tmp",
        "/private/var/folders",
        &text(&profile.data_dir),
    ];
    let hidden = hidden
        .iter()
        .map(|path| format!("(subpath {})", quote(Path::new(path))))
        .collect::<Vec<_>>()
        .join(" ");
    let writable: Vec<&PathBuf> = profile.write.iter().chain([&profile.tmp]).collect();
    let system = system_set();
    let shown: Vec<&PathBuf> = system
        .iter()
        .chain(writable.iter().copied())
        .chain(&profile.read)
        .chain(&profile.program_roots)
        .collect();
    let locked: Vec<&PathBuf> = profile.read_only_over.iter().collect();
    // Resolving a path (`realpath`, `getcwd`, what jj and git do) looks at every
    // directory above it. Their metadata is shown, never their contents.
    let mut parents: Vec<&Path> = shown
        .iter()
        .flat_map(|path| path.ancestors().skip(1))
        .filter(|dir| *dir != Path::new("/"))
        .collect();
    parents.sort();
    parents.dedup();
    let parents = parents
        .iter()
        .map(|dir| format!("(literal {})", quote(dir)))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "(version 1)\n(allow default)\n\
         (deny file-write*)\n\
         (allow file-write* {writes} (literal \"/dev/null\") (regex #\"^/dev/(tty|fd/)\"))\n\
         (deny file-read* {hidden})\n\
         (deny network-outbound (remote unix-socket (subpath \"/private/tmp\") (subpath \"/Users\")))\n\
         (allow file-read* {reads})\n\
         (allow file-read-metadata {parents})\n\
         (deny file-write* {locks})\n",
        writes = subpaths(&writable),
        reads = subpaths(&shown),
        locks = subpaths(&locked),
    )
}
