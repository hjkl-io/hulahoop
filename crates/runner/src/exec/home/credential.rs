//! The credential a run signs in with: a stored connector's, or the host's own.

use super::files::{read_home_file, remove_home_file, safe_home_path, write_private_file};
use super::*;
use std::env;
use std::fs;

/// Whether the run signs in with a stored connector rather than the host's
/// own login.
pub(super) fn credential_supplied(spec: &Value) -> bool {
    spec.get("credential").is_some_and(|credential| {
        credential["env"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
            || credential["files"]
                .as_array()
                .is_some_and(|items| !items.is_empty())
    })
}

/// Left in a home while it holds a connector's login. A host-login run that
/// finds it replaces the login files with the host's; without it the home's
/// files came from the host, and a newer one is a refresh worth keeping.
pub(in crate::exec) const CONNECTOR_MARKER: &str = ".hulahoop-connector-login";

/// The only files a credential may write, relative to `HOME`.
pub(in crate::exec) const LOGIN_FILES: [&str; 2] = [PI_AUTH_FILE, CLAUDE_CREDENTIALS_FILE];
/// The files a host-login run takes from the host. Pi has no host login.
pub(super) const HOST_LOGIN_FILES: [&str; 1] = [CLAUDE_CREDENTIALS_FILE];

/// The OAuth login a harness rewrote during the run, when it differs from the
/// one the run was given. The file is read only when it is a plain file inside
/// the home: a symlink could point at a login that is not this connector's.
pub(in crate::exec) fn refreshed_login(spec: &Value, home: &Path) -> Option<(Refresh, Value)> {
    let credential = spec.get("credential")?;
    let refresh: Refresh = serde_json::from_value(credential.get("refresh")?.clone()).ok()?;
    if !LOGIN_FILES.contains(&refresh.file.as_str()) {
        return None;
    }
    let written = credential["files"]
        .as_array()?
        .iter()
        .find(|file| file.get(0).and_then(Value::as_str) == Some(refresh.file.as_str()))
        .and_then(|file| file.get(1)?.as_str())
        .and_then(|contents| refresh.entry_in(contents));
    let current = refresh.entry_in(&read_home_file(home, &refresh.file).ok()?)?;
    (written.as_ref() != Some(&current)).then_some((refresh, current))
}

/// Agent runs and Lumi use the same credential boundary. A stored connector
/// wins over inherited host keys, particularly when it represents a subscription.
pub(in crate::exec) fn apply_credential(
    env: &mut Vec<(String, String)>,
    spec: &Value,
    home: &Path,
) -> Result<()> {
    let host_home = env::var_os("HOME").map(PathBuf::from);
    apply_credential_from(env, spec, home, host_home.as_deref())
}

/// [`apply_credential`] with the host's home named, so a test can stand one in.
pub(in crate::exec) fn apply_credential_from(
    env: &mut Vec<(String, String)>,
    spec: &Value,
    home: &Path,
    host_home: Option<&Path>,
) -> Result<()> {
    // Pi's login comes from the credential below or not at all.
    remove_home_file(home, PI_AUTH_FILE)?;
    if credential_supplied(spec) {
        // A chosen connector must not silently fall back to a different host
        // subscription when the CLI sees an old login in this reused home.
        for relative in LOGIN_FILES {
            remove_home_file(home, relative)?;
        }
    } else {
        // A connector's login a killed runner never removed: start from the
        // host's own files, however new the leftovers look. Without the
        // marker `seed_home` already kept the newer of host and home, which
        // keeps a refresh an earlier host-login run made.
        let leftover = home.join(CONNECTOR_MARKER).exists();
        for relative in HOST_LOGIN_FILES.iter().filter(|_| leftover) {
            remove_home_file(home, relative)?;
            let Some(source) = host_home.map(|host| host.join(relative)) else {
                continue;
            };
            if !source.is_file() {
                continue;
            }
            let contents = fs::read_to_string(&source)
                .with_context(|| format!("reading the host's {relative}"))?;
            write_private_file(&safe_home_path(home, relative)?, &contents)
                .with_context(|| format!("copying the host's {relative} into the run's home"))?;
        }
        if leftover {
            let _ = fs::remove_file(home.join(CONNECTOR_MARKER));
        }
        for key in contract::CREDENTIAL_ENV {
            if let Ok(value) = env::var(key) {
                env.push((key.into(), value));
            }
        }
    }
    if let Some(credential) = spec.get("credential") {
        for entry in credential["env"].as_array().into_iter().flatten() {
            if let (Some(name), Some(value)) = (
                entry.get(0).and_then(Value::as_str),
                entry.get(1).and_then(Value::as_str),
            ) {
                env.push((name.to_string(), value.to_string()));
            }
        }
        for entry in credential["files"].as_array().into_iter().flatten() {
            if let (Some(relative), Some(contents)) = (
                entry.get(0).and_then(Value::as_str),
                entry.get(1).and_then(Value::as_str),
            ) {
                if !LOGIN_FILES.contains(&relative) {
                    bail!("invalid credential destination");
                }
                let path = safe_home_path(home, relative)?;
                write_private_file(&path, contents)
                    .with_context(|| format!("writing {relative} into the run's home"))?;
                let marker = home.join(CONNECTOR_MARKER);
                if !marker.exists() {
                    write_private_file(&marker, "")
                        .context("marking the run's home as holding a connector's login")?;
                }
            }
        }
    }
    Ok(())
}
