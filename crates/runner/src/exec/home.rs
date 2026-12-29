//! A run's home directory and the logins placed in it: what is copied from the
//! host, what the server supplies, and what is handed back.

use super::*;
use std::env;
use std::fs;

mod agent_env;
mod credential;
mod files;
mod host_login;
mod seed;

pub(super) use agent_env::agent_env;
pub(super) use credential::{apply_credential, refreshed_login, LOGIN_FILES};
#[cfg(test)]
pub(super) use credential::{apply_credential_from, CONNECTOR_MARKER};
#[cfg(test)]
pub(super) use files::remove_home_file;
pub(crate) use files::write_private_file;
pub(super) use files::{read_home_file, safe_home_path};
pub(super) use host_login::{login_cache, HostLogin, LoginFiles};
pub(super) use seed::seed_home;
#[cfg(test)]
pub(super) use seed::{refresh_login, seed_home_from};

/// A run's own harness home, `home/runs/<run id>`, empty, created and made
/// absolute. Runs share the host, so they cannot share a home: one run's
/// connector login would sign another in, its removal would pull the login
/// from under another, and seeding a home clears it under any agent using it.
/// Everything the agent is handed has to be absolute: its working directory is
/// the checkout, so a relative home resolves to nothing and pi reports a
/// missing API key instead of a missing directory. The run id must be a uuid,
/// which also keeps it from naming a path outside `home/runs/`.
pub(super) fn run_home(data_dir: &Path, run_id: &str) -> Result<PathBuf> {
    let id =
        uuid::Uuid::parse_str(run_id).with_context(|| format!("run id {run_id} is not a uuid"))?;
    let home = data_dir.join("home/runs").join(id.to_string());
    // What a killed runner left under this id belongs to no run now.
    if home.exists() {
        fs::remove_dir_all(&home)
            .with_context(|| format!("clearing a stale run home at {}", home.display()))?;
    }
    fs::create_dir_all(&home)?;
    Ok(fs::canonicalize(&home)?)
}

/// Deletes a run's home once the run is over, after the hand-back has read
/// it. Best effort: what is left goes when the runner next starts.
pub(super) fn remove_run_home(data_dir: &Path, run_id: &str) {
    if let Ok(id) = uuid::Uuid::parse_str(run_id) {
        let _ = fs::remove_dir_all(data_dir.join("home/runs").join(id.to_string()));
    }
}

/// Removes the homes of runs and probes a killed runner left behind. It runs
/// before the runner claims anything, so none of them belongs to live work.
pub fn prune_run_homes(data_dir: &Path) -> usize {
    let mut pruned = 0;
    for kind in ["runs", "preflight"] {
        let Ok(homes) = fs::read_dir(data_dir.join("home").join(kind)) else {
            continue;
        };
        for home in homes.flatten() {
            if fs::remove_dir_all(home.path()).is_ok() {
                pruned += 1;
            }
        }
    }
    pruned
}

/// The host's own home, where its logins live.
pub(super) fn host_home() -> Option<PathBuf> {
    env::var_os("HOME").map(PathBuf::from)
}
