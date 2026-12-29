//! Private homes for Pi under `DATA_DIR/signin`, and the start-up sweep.

use anyhow::Result;
use std::fs;
use std::fs::{DirBuilder, Permissions};
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// A private, empty home for one login: Pi writes the login here and nowhere
/// else, and the directory goes when the sign-in ends.
pub(super) fn scratch_home(data_dir: &Path, id: Uuid) -> Result<PathBuf> {
    private_dir(&signin_root(data_dir)?, &id.to_string())
}

/// A private, empty home for one use of Pi with a login in it (a central
/// refresh), beside the sign-in homes so the start-up sweep covers it too.
pub(crate) fn private_home(data_dir: &Path, purpose: &str) -> Result<PathBuf> {
    private_dir(
        &signin_root(data_dir)?,
        &format!("{purpose}-{}", Uuid::now_v7()),
    )
}

/// `DATA_DIR/signin`, owner-only from the moment it exists.
fn signin_root(data_dir: &Path) -> Result<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let root = data_dir.join("signin");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    fs::set_permissions(&root, Permissions::from_mode(0o700))?;
    Ok(root)
}

/// A new directory created owner-only, never widened and narrowed after.
fn private_dir(root: &Path, name: &str) -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let home = root.join(name);
    DirBuilder::new().mode(0o700).create(&home)?;
    Ok(home)
}

/// Remove every sign-in and refresh home a stopped server left behind: one
/// killed between Pi writing a login and the cleanup would otherwise keep live
/// tokens on disk. Run at start-up, before any sign-in can begin.
pub fn sweep(data_dir: &Path) {
    let Ok(entries) = fs::read_dir(data_dir.join("signin")) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let removed = match entry.file_type() {
            Ok(kind) if kind.is_dir() => fs::remove_dir_all(&path),
            _ => fs::remove_file(&path),
        };
        if let Err(error) = removed {
            tracing::warn!(path = %path.display(), %error, "could not remove a leftover sign-in home");
        }
    }
}
