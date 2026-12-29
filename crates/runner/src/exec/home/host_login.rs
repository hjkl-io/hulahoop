//! The host's login in a run's home: the cache a refresh is kept in, and the
//! login files that leave the home with the run.

use super::credential::{credential_supplied, CONNECTOR_MARKER, HOST_LOGIN_FILES, LOGIN_FILES};
use super::files::{checked_home_path, read_home_file, remove_home_file, replace_home_file};
use super::*;
use std::fs;
use std::sync::Mutex;

/// Where host-login runs of this spec's adapter keep a login their harness
/// refreshed, for the next host-login run: `home/<adapter>`, the home every
/// run of the adapter shared before runs had homes of their own.
pub(in crate::exec) fn login_cache(spec: &Value, data_dir: &Path) -> PathBuf {
    let adapter =
        Adapter::parse(spec["adapter"].as_str().unwrap_or_default()).unwrap_or(Adapter::Pi);
    contract::scratch_home(data_dir, adapter)
}

/// Host-login runs that share the login cache take turns at it.
pub(super) static LOGIN_CACHE: Mutex<()> = Mutex::new(());

/// The host's login as a host-login run started with it, and the cache the
/// run's refresh goes back to.
///
/// A harness that refreshes a subscription's token rewrites its login file,
/// and the provider may rotate the refresh token away with it, so the host's
/// own copy can be the stale one. Each run has a home of its own that goes
/// with the run, so a refresh is kept in the adapter's login cache instead,
/// and the next host-login run starts on it when it is newer than the host's.
pub(in crate::exec) struct HostLogin {
    cache: PathBuf,
    seeded: Vec<(&'static str, Option<String>)>,
}

impl HostLogin {
    /// For a run on the host's login, after its home was seeded from the
    /// host: a newer refresh from the cache replaces the host's file. None for
    /// a run on a stored connector, whose login is handed back to the server.
    pub(in crate::exec) fn take(
        spec: &Value,
        home: &Path,
        cache: &Path,
        host: Option<&Path>,
    ) -> Option<HostLogin> {
        if credential_supplied(spec) {
            return None;
        }
        let _turn = LOGIN_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if fs::create_dir_all(cache).is_ok() {
            // The shared home of an older runner may hold a connector's login;
            // that is no host login to start a run on.
            if cache.join(CONNECTOR_MARKER).exists() {
                for relative in HOST_LOGIN_FILES {
                    let _ = remove_home_file(cache, relative);
                }
                let _ = fs::remove_file(cache.join(CONNECTOR_MARKER));
            }
            for relative in HOST_LOGIN_FILES {
                // Without a host login the run has none: a cached one would
                // outlive the person signing out.
                let Some(host_time) = host
                    .and_then(|host| fs::metadata(host.join(relative)).ok())
                    .and_then(|meta| meta.modified().ok())
                else {
                    continue;
                };
                let cached_time = checked_home_path(cache, relative, false)
                    .ok()
                    .flatten()
                    .and_then(|path| fs::symlink_metadata(path).ok())
                    .filter(|meta| meta.is_file())
                    .and_then(|meta| meta.modified().ok());
                if cached_time.is_none_or(|cached| cached <= host_time) {
                    continue;
                }
                if let Ok(contents) = read_home_file(cache, relative) {
                    if let Err(error) = replace_home_file(home, relative, &contents) {
                        tracing::warn!(file = relative, %error, "could not start a run on its refreshed login");
                    }
                }
            }
        }
        let seeded = HOST_LOGIN_FILES
            .iter()
            .map(|relative| (*relative, read_home_file(home, relative).ok()))
            .collect();
        Some(HostLogin {
            cache: cache.to_path_buf(),
            seeded,
        })
    }

    /// After the run: a login its harness rewrote goes to the cache, for the
    /// next host-login run. One it left alone changes nothing, so a run that
    /// started before another's refresh never puts the older login back.
    pub(in crate::exec) fn keep(&self, home: &Path) {
        let _turn = LOGIN_CACHE
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for (relative, seeded) in &self.seeded {
            let Ok(now) = read_home_file(home, relative) else {
                continue;
            };
            if seeded.as_deref() == Some(now.as_str()) {
                continue;
            }
            if let Err(error) = replace_home_file(&self.cache, relative, &now) {
                tracing::warn!(file = relative, %error, "could not keep a refreshed host login");
            }
        }
    }
}

/// The login files a run's credential writes into its home, removed when this
/// goes out of scope — after the hand-back, and on every error path too. A
/// run's home goes with the run, but a Lumi or probe home outlives a failed
/// removal, and a file left behind there must not sign anything else in.
pub(in crate::exec) struct LoginFiles {
    home: PathBuf,
    files: Vec<String>,
}

impl LoginFiles {
    pub(in crate::exec) fn new(spec: &Value, home: &Path) -> Self {
        let files = spec["credential"]["files"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|file| file.get(0).and_then(Value::as_str))
            .filter(|relative| LOGIN_FILES.contains(relative))
            .map(str::to_string)
            .collect();
        LoginFiles {
            home: home.to_path_buf(),
            files,
        }
    }
}

impl Drop for LoginFiles {
    fn drop(&mut self) {
        let mut removed = true;
        for relative in &self.files {
            if let Err(error) = remove_home_file(&self.home, relative) {
                removed = false;
                tracing::warn!(file = %relative, %error, "could not remove a run's login file");
            }
        }
        // The marker outlives a failed removal, so the next host-login run
        // still knows to replace what is left.
        if removed && !self.files.is_empty() {
            let _ = fs::remove_file(self.home.join(CONNECTOR_MARKER));
        }
    }
}
