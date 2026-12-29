//! Reading, writing and removing a login file in a home through no symlink.

use super::*;
use nix::libc::{O_NOFOLLOW, O_NONBLOCK};
use std::fs;
use std::fs::OpenOptions;
use std::io::ErrorKind;
use std::path::Component;

/// A login file is a few hundred bytes; anything this big is not one.
pub(super) const LOGIN_FILE_CAP: u64 = 64 * 1024;

/// Writes `contents` as the login file `relative` under `home`, replacing
/// what is there, through no symlink.
pub(super) fn replace_home_file(home: &Path, relative: &str, contents: &str) -> Result<()> {
    let path = safe_home_path(home, relative)?;
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    write_private_file(&path, contents)
}

/// A CLI-writable home can contain symlinks left by an earlier run. Keep host
/// credentials under the canonical scratch root and reject symlinked parents.
pub(in crate::exec) fn safe_home_path(home: &Path, relative: &str) -> Result<PathBuf> {
    let path = checked_home_path(home, relative, true)?.context("credential path has no parent")?;
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_symlink()) {
        bail!("symlink in credential path");
    }
    Ok(path)
}

/// `relative` under `home` when every directory on the way is a real directory
/// (no symlink) inside the canonical home. A missing directory is created when
/// `create` is set, and otherwise means there is nothing there: `None`. The
/// last component is not checked; each caller decides what a symlink there
/// means.
pub(super) fn checked_home_path(
    home: &Path,
    relative: &str,
    create: bool,
) -> Result<Option<PathBuf>> {
    let root = home.canonicalize()?;
    let parts: Vec<_> = Path::new(relative).components().collect();
    if parts.is_empty()
        || parts
            .iter()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        bail!("invalid home path");
    }
    let mut directory = home.to_path_buf();
    for part in &parts[..parts.len() - 1] {
        directory.push(part);
        match fs::symlink_metadata(&directory) {
            Ok(meta) if meta.file_type().is_symlink() => bail!("symlink in credential path"),
            Ok(meta) if !meta.is_dir() => bail!("credential path is not a directory"),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {
                if !create {
                    return Ok(None);
                }
                fs::create_dir(&directory)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    if !directory.canonicalize()?.starts_with(&root) {
        bail!("credential path left scratch home");
    }
    Ok(Some(home.join(relative)))
}

/// Remove a login file from a home without following a symlink on the way:
/// a symlinked `.pi` must not lead the removal to the host's own login. A
/// symlink in the file's own place is removed as the link it is.
pub(in crate::exec) fn remove_home_file(home: &Path, relative: &str) -> Result<()> {
    let Some(path) = checked_home_path(home, relative, false)? else {
        return Ok(());
    };
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

/// A login file the harness may have rewritten, read only when it is a plain
/// file inside the home reached through no symlink, and at most
/// [`LOGIN_FILE_CAP`] bytes: the agent controls this directory.
pub(in crate::exec) fn read_home_file(home: &Path, relative: &str) -> Result<String> {
    use std::io::Read;
    use std::os::unix::fs::OpenOptionsExt;
    let path = checked_home_path(home, relative, false)?.context("no such login file")?;
    let file = OpenOptions::new()
        // Non-blocking too, so a FIFO planted in the file's place cannot
        // stall the runner; a regular file reads the same either way.
        .read(true)
        .custom_flags(O_NOFOLLOW | O_NONBLOCK)
        .open(&path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > LOGIN_FILE_CAP {
        bail!("not a login file");
    }
    let mut contents = String::new();
    file.take(LOGIN_FILE_CAP + 1)
        .read_to_string(&mut contents)?;
    if contents.len() as u64 > LOGIN_FILE_CAP {
        bail!("login file too large");
    }
    Ok(contents)
}

/// A credentials file the CLI will read. Owner-only and created exclusively,
/// so a stale hardlink or symlink cannot redirect a host login into the checkout.
pub(crate) fn write_private_file(path: &Path, contents: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .custom_flags(O_NOFOLLOW)
        .mode(0o600)
        .open(path)?;
    file.write_all(contents.as_bytes())?;
    Ok(())
}
