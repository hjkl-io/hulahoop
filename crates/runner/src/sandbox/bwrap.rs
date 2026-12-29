//! Bubblewrap, the Linux sandbox: its binary and its flags.

use super::profile::{system_set, Profile};
use super::{text, BWRAP_VAR};
use std::path::Path;
use std::{env, fs};

/// The bubblewrap binary: `HULAHOOP_BWRAP`, else `bwrap` on the runner's PATH,
/// made absolute because the child's own PATH is not the runner's.
pub(super) fn bwrap_program() -> String {
    let named = env::var(BWRAP_VAR).unwrap_or_else(|_| "bwrap".to_string());
    if named.contains('/') {
        return named;
    }
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .map(|dir| dir.join(&named))
        .find(|candidate| candidate.is_file())
        .map(|found| found.to_string_lossy().to_string())
        .unwrap_or(named)
}

/// Bubblewrap's flags: a new root that holds only what is bound into it. The
/// order matters: a bind over a bind wins, so the read-only files come after the
/// trees they sit in, and the root is made read-only last.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) fn bwrap_args(profile: &Profile, cwd: &Path) -> Vec<String> {
    fn bind(args: &mut Vec<String>, flag: &str, path: &Path) {
        args.extend([flag.to_string(), text(path), text(path)]);
    }
    let mut args: Vec<String> = ["--die-with-parent", "--unshare-pid"]
        .map(String::from)
        .to_vec();
    for root in system_set() {
        match fs::read_link(&root) {
            Ok(target) => args.extend(["--symlink".into(), text(&target), text(&root)]),
            Err(_) => bind(&mut args, "--ro-bind", &root),
        }
    }
    // The run's temporary directory is also `/tmp`, bound first so what is bound
    // below it sits on top. Not when the run's own paths live under `/tmp`:
    // anything written there would then be writable.
    let under_tmp = profile
        .write
        .iter()
        .chain(&profile.read)
        .chain(&profile.program_roots)
        .any(|path| path.starts_with("/tmp"));
    if !under_tmp {
        args.extend(["--bind".into(), text(&profile.tmp), "/tmp".into()]);
    }
    for path in profile.read.iter().chain(&profile.program_roots) {
        bind(&mut args, "--ro-bind", path);
    }
    for path in &profile.write {
        bind(&mut args, "--bind", path);
    }
    for path in &profile.read_only_over {
        bind(&mut args, "--ro-bind", path);
    }
    args.extend(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/dev/shm"].map(String::from));
    args.extend(["--chdir".into(), text(cwd)]);
    args.extend(["--remount-ro".into(), "/".into()]);
    args
}
