//! Seeding a home before a harness starts: what it may keep, and what comes from the host.

use super::files::{safe_home_path, write_private_file};
use super::*;
use crate::environment;
use std::env;
use std::ffi::OsStr;
use std::fs;
use std::process::Command;

/// What a harness may keep in its home under `.pi/agent`: a connector's login
/// for the run and Pi's model catalogue. Settings, packages, extensions, skills, prompts and MCP
/// configuration are the user's own setup and stay on the host.
pub(super) const PI_HOME_KEEPS: [&str; 2] = ["auth.json", "models-store.json"];

/// What a harness may keep under `.claude`: the login. Claude Code recreates
/// its runtime state; settings, hooks, plugins, skills, agents, commands and
/// `CLAUDE.md` stay on the host.
pub(super) const CLAUDE_HOME_KEEPS: [&str; 1] = [".credentials.json"];

/// Refresh the host login in a scratch home before each invocation. Both CLIs
/// store credentials under `$HOME`, and subscriptions can rotate their tokens.
/// Everything else a harness would read from its home is cleared, so a run
/// sees only what Hulahoop hands it, never the user's extensions or skills.
pub(in crate::exec) fn seed_home(home: &Path) {
    let real_home = env::var_os("HOME").map(PathBuf::from);
    seed_home_from(home, real_home.as_deref());
}

/// [`seed_home`] with the host's home named, so a test can stand one in.
pub(in crate::exec) fn seed_home_from(home: &Path, real_home: Option<&Path>) {
    let pi_dst = home.join(".pi/agent");
    let claude_dst = home.join(".claude");
    keep_only(home, &pi_dst, &PI_HOME_KEEPS);
    keep_only(home, &claude_dst, &CLAUDE_HOME_KEEPS);
    // Claude Code keeps MCP servers and project trust in `~/.claude.json`.
    for stray in [".claude.json", ".claude.json.backup"] {
        if let Ok(path) = safe_home_path(home, stray) {
            let _ = fs::remove_file(path);
        }
    }
    let Some(real_home) = real_home else {
        return;
    };
    // Only the catalogue: the host's own `auth.json` never reaches a run.
    let pi_src = real_home.join(".pi/agent/models-store.json");
    if pi_src.exists() && fs::create_dir_all(&pi_dst).is_ok() {
        refresh_login(&pi_src, &pi_dst.join("models-store.json"), home);
    }
    // An environment's configuration in the person's home can be what keeps
    // it from starting from nothing in a run's fresh home.
    let configs = environment::footprints().flat_map(|footprint| footprint.home_config.iter());
    for config in configs {
        let (src, dst) = (real_home.join(config), home.join(config));
        if src.exists() && !dst.exists() {
            let _ = Command::new("cp").arg("-r").arg(&src).arg(&dst).output();
        }
    }
    let claude_src = real_home.join(".claude");
    if claude_src.exists() {
        let _ = fs::create_dir_all(&claude_dst);
        for name in CLAUDE_HOME_KEEPS {
            refresh_login(&claude_src.join(name), &claude_dst.join(name), home);
        }
    } else {
        let _ = fs::remove_file(claude_dst.join(".credentials.json"));
    }
}

/// Remove everything in `dir` but the named entries. A symlinked `dir` (an
/// agent can plant one in its own home) is removed as a link, never followed.
pub(super) fn keep_only(home: &Path, dir: &Path, keep: &[&str]) {
    let Ok(relative) = dir.strip_prefix(home) else {
        return;
    };
    let Some(relative) = relative.to_str() else {
        return;
    };
    // Walk down from the home: the first link found is removed as a link (its
    // parents are real directories by then), and nothing below it is touched.
    let mut walked = home.to_path_buf();
    for part in Path::new(relative).components() {
        walked.push(part);
        match fs::symlink_metadata(&walked) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let _ = fs::remove_file(&walked);
                return;
            }
            Ok(meta) if meta.is_dir() => {}
            _ => return,
        }
    }
    let Ok(entries) = fs::read_dir(&walked) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if keep.iter().any(|kept| name == OsStr::new(kept)) {
            continue;
        }
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
            _ => fs::remove_file(&path),
        };
        if let Err(error) = removed {
            tracing::warn!(path = %path.display(), %error, "could not clear a harness home entry");
        }
    }
}

pub(in crate::exec) fn refresh_login(source: &Path, destination: &Path, home: &Path) {
    let Ok(relative) = destination.strip_prefix(home) else {
        return;
    };
    let Some(relative) = relative.to_str() else {
        return;
    };
    let Ok(path) = safe_home_path(home, relative) else {
        return;
    };
    if !source.exists() {
        let _ = fs::remove_file(path);
        return;
    }
    let host_newer = match (fs::metadata(source), fs::metadata(&path)) {
        (Ok(host), Ok(scratch)) => host.modified().ok() >= scratch.modified().ok(),
        _ => true,
    };
    if !host_newer {
        return;
    }
    if let Ok(contents) = fs::read_to_string(source) {
        if path.exists() && fs::remove_file(&path).is_err() {
            return;
        }
        let _ = write_private_file(&path, &contents);
    }
}
