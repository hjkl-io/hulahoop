//! What a run may touch. One profile per run, built from the paths its turn
//! needs, and one wrapper that puts any command line inside it: bubblewrap on
//! Linux, Seatbelt (`sandbox-exec`) on macOS. `docs/SANDBOX.md` lists the sets.
//!
//! Everything that runs code from the task goes through [`wrap`]; nothing else
//! decides what the sandbox is. It fails closed: a missing or unusable tool is
//! an error the run reports, never a run without the sandbox.

mod bwrap;
mod cache;
mod confinement;
mod profile;
mod seatbelt;

#[cfg(not(target_os = "macos"))]
use bwrap::bwrap_args;
use bwrap::bwrap_program;
#[cfg(unix)]
pub use confinement::own_session;
pub use confinement::Confinement;
#[cfg(test)]
use profile::canonical;
pub use profile::{Mode, Profile, TurnPaths};
#[cfg(any(test, target_os = "macos"))]
use seatbelt::seatbelt_profile;

use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// The environment variable that names the bubblewrap binary.
pub const BWRAP_VAR: &str = "HULAHOOP_BWRAP";

/// `path_env` with every entry canonical, and only the ones the sandbox shows.
pub fn sandbox_path(path_env: &str, profile: &Profile) -> String {
    let mut kept: Vec<PathBuf> = Vec::new();
    for entry in env::split_paths(path_env) {
        let Ok(entry) = fs::canonicalize(&entry) else {
            continue;
        };
        if profile.readable(&entry) && !kept.contains(&entry) {
            kept.push(entry);
        }
    }
    env::join_paths(kept)
        .map(|joined| joined.to_string_lossy().to_string())
        .unwrap_or_default()
}

/// The argv of the platform tool around `argv`. On macOS it also writes the
/// profile to `<artifact_dir>/sandbox.sb`.
pub fn wrap(profile: &Profile, cwd: &Path, argv: &[String]) -> Result<Vec<String>> {
    #[cfg(target_os = "macos")]
    {
        let file = profile.artifact_dir.join("sandbox.sb");
        fs::write(&file, seatbelt_profile(profile))
            .with_context(|| format!("writing {}", file.display()))?;
        let mut out = vec![
            "sandbox-exec".to_string(),
            "-f".into(),
            file.to_string_lossy().to_string(),
        ];
        out.extend(argv.iter().cloned());
        let _ = cwd;
        Ok(out)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let mut out = vec![bwrap_program()];
        out.extend(bwrap_args(profile, cwd));
        out.push("--".into());
        out.extend(argv.iter().cloned());
        Ok(out)
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().to_string()
}

/// Whether the sandbox can run here. The error is a sentence a person can act on.
pub fn check_available() -> Result<()> {
    check_tool(&bwrap_program())
}

/// [`check_available`] for a named bubblewrap, so a test need not touch the
/// environment.
pub fn check_tool(program: &str) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = program;
        let probe = Command::new("sandbox-exec")
            .args(["-p", "(version 1)(allow default)", "true"])
            .output()
            .context(
                "the agent sandbox needs sandbox-exec, which was not found. Set HULAHOOP_AGENT_SANDBOX=off to run without it",
            )?;
        if !probe.status.success() {
            bail!(
                "sandbox-exec refused to run: {}. Set HULAHOOP_AGENT_SANDBOX=off to run without the sandbox",
                String::from_utf8_lossy(&probe.stderr).trim()
            );
        }
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let probe = Command::new(program)
            .args(["--ro-bind", "/", "/", "--unshare-pid", "true"])
            .output()
            .with_context(|| {
                format!(
                    "the agent sandbox needs bubblewrap, and `{program}` could not be run. Install bwrap, put it on PATH, or name it in {BWRAP_VAR}; or set HULAHOOP_AGENT_SANDBOX=off to run without the sandbox"
                )
            })?;
        if !probe.status.success() {
            bail!(
                "bubblewrap could not start a sandbox: {}. Run `hulahoop install` again to set it up, or see docs/SANDBOX.md, \"Known limits\". Or set HULAHOOP_AGENT_SANDBOX=off to run without the sandbox",
                String::from_utf8_lossy(&probe.stderr).trim()
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "sandbox/tests/seatbelt_tests.rs"]
mod seatbelt_tests;
