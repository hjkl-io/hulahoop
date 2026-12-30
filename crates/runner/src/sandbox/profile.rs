//! A run's profile: the paths it may write and read, and how they are found.

use crate::environment;
use anyhow::{bail, Context, Result};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::{env, fs};

/// Extra read-only paths, colon separated. There is no write counterpart.
const READ_VAR: &str = "HULAHOOP_SANDBOX_READ";

/// Whether a spec asks for the sandbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    On,
    Off,
}

impl Mode {
    /// `"sandbox": "off"` turns it off; a missing field or anything else is on.
    pub fn from_spec(spec: &Value) -> Mode {
        if spec["sandbox"] == "off" {
            Mode::Off
        } else {
            Mode::On
        }
    }
}

/// The paths one turn is given.
pub struct TurnPaths<'a> {
    pub workdir: &'a Path,
    pub home: &'a Path,
    pub artifact_dir: &'a Path,
    pub mirror: Option<&'a Path>,
    pub cache: Option<&'a Path>,
}

/// What a run may touch. Every path is canonical and existed when it was built.
#[derive(Debug, Clone)]
pub struct Profile {
    /// Writable trees.
    pub write: Vec<PathBuf>,
    /// Read-only trees beyond the system set.
    pub read: Vec<PathBuf>,
    /// Files inside a writable tree that stay read-only: the repository's
    /// config and hooks, which the runner's own git and jj read.
    pub read_only_over: Vec<PathBuf>,
    /// The run's temporary directory (`TMPDIR`).
    pub tmp: PathBuf,
    /// What the harness program needs to be read.
    pub program_roots: Vec<PathBuf>,
    pub(super) data_dir: PathBuf,
    /// Where the macOS profile is written.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) artifact_dir: PathBuf,
}

/// Where the data directory keeps what no agent may reach, besides what each
/// environment keeps there (its footprint's `data_dirs`).
const DENIED_IN_DATA: [&str; 3] = ["secrets", "signin", "backups"];

/// Whether `name`, a directory under the data directory, is kept from agents.
fn denied_in_data(name: &str) -> bool {
    DENIED_IN_DATA.contains(&name)
        || environment::footprints().any(|footprint| footprint.data_dirs.contains(&name))
}

impl Profile {
    /// The profile of a turn. Fails when a writable path would reach into what
    /// the data directory keeps from agents, which is a bug in the caller.
    pub fn for_paths(paths: &TurnPaths, data_dir: &Path) -> Result<Profile> {
        let data_dir = canonical(data_dir)?;
        let tmp =
            canonical(&paths.home.join("tmp")).or_else(|_| make_dir(&paths.home.join("tmp")))?;
        let mut write = vec![
            canonical(paths.workdir)?,
            canonical(paths.home)?,
            canonical(paths.artifact_dir)?,
        ];
        let mut read_only_over = Vec::new();
        if let Some(mirror) = paths.mirror {
            let mirror = canonical(mirror)?;
            write.push(make_dir(&mirror.join(".jj"))?);
            write.push(make_dir(&mirror.join(".git"))?);
            // The runner's own jj and git read these; an agent that could write
            // them would run code as the runner (`core.fsmonitor`, `pre-push`).
            read_only_over.push(make_dir(&mirror.join(".git/hooks"))?);
            read_only_over.push(make_file(&mirror.join(".git/config"))?);
            read_only_over.push(make_dir(&mirror.join(".jj/repo"))?.join("config.toml"));
            make_file(&mirror.join(".jj/repo/config.toml"))?;
        }
        if let Some(cache) = paths.cache {
            write.push(make_dir(cache)?);
        }
        for path in &write {
            let inside = path
                .strip_prefix(&data_dir)
                .ok()
                .and_then(|rest| rest.components().next())
                .is_some_and(|first| denied_in_data(&first.as_os_str().to_string_lossy()));
            if data_dir.starts_with(path) || inside {
                bail!("{} is not a path a run may write", path.display());
            }
        }
        let mut read = Vec::new();
        for extra in env::var(READ_VAR).unwrap_or_default().split(':') {
            if let Ok(path) = canonical(Path::new(extra)) {
                if !extra.is_empty() {
                    read.push(path);
                }
            }
        }
        if let Ok(script) = env::var("HULAHOOP_FAKE_SCRIPT") {
            if let Ok(path) = canonical(Path::new(&script)) {
                read.push(path);
            }
        }
        Ok(Profile {
            write,
            read,
            read_only_over,
            tmp,
            program_roots: Vec::new(),
            artifact_dir: canonical(paths.artifact_dir)?,
            data_dir,
        })
    }

    /// Shows the run the files it was handed by name: a task's attachments and
    /// its project's artifacts. Only files inside the data directory's artifact
    /// store are taken, one by one, so the rest of the store stays hidden; a
    /// path that is missing or lies elsewhere is left out.
    pub fn with_reference_files(&mut self, files: &[PathBuf]) {
        let store = self.data_dir.join("artifacts");
        for file in files {
            let Ok(path) = canonical(file) else {
                continue;
            };
            if path.is_file() && path.starts_with(&store) && !self.read.contains(&path) {
                self.read.push(path);
            }
        }
    }

    /// Shows the run its project's reference copies, read-only. Only a
    /// directory that is exactly `reference/<uuid>` under the data directory is
    /// taken; anything else is left out.
    pub fn with_reference_repos(&mut self, dirs: &[PathBuf]) {
        let store = self.data_dir.join("reference");
        for dir in dirs {
            let Ok(path) = canonical(dir) else {
                continue;
            };
            let named_by_id = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| uuid::Uuid::parse_str(name).is_ok());
            if path.is_dir()
                && path.parent() == Some(store.as_path())
                && named_by_id
                && !self.read.contains(&path)
            {
                self.read.push(path);
            }
        }
    }

    /// Resolves `program` against `path_env`, makes it absolute and canonical,
    /// and adds what it needs to be readable: its `node_modules` root, or its
    /// directory. Returns the program to run.
    pub fn with_program(&mut self, program: &str, path_env: &str) -> Result<String> {
        let found = if program.contains('/') {
            PathBuf::from(program)
        } else {
            env::split_paths(path_env)
                .map(|dir| dir.join(program))
                .find(|candidate| candidate.is_file())
                .with_context(|| format!("{program} is not on the sandbox's PATH"))?
        };
        let found = canonical(&found).with_context(|| format!("resolving {program}"))?;
        let root = found
            .ancestors()
            .filter(|dir| dir.file_name().is_some_and(|name| name == "node_modules"))
            .last()
            .map(Path::to_path_buf)
            .or_else(|| found.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| found.clone());
        if !self.readable(&root) {
            self.program_roots.push(root);
        }
        Ok(found.to_string_lossy().to_string())
    }

    /// Whether the sandbox already shows `path`.
    pub(super) fn readable(&self, path: &Path) -> bool {
        system_set()
            .iter()
            .chain(&self.write)
            .chain(&self.read)
            .chain(&self.program_roots)
            .any(|root| path.starts_with(root))
    }

    /// A stable name for what this profile allows: the tool, and an FNV-1a hash
    /// of the paths. Stored on the run, so a run says what it ran under.
    pub fn fingerprint(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let lists = [
            &self.write,
            &self.read,
            &self.read_only_over,
            &self.program_roots,
        ];
        for list in lists {
            for path in list {
                for byte in path.as_os_str().as_encoded_bytes().iter().chain(b"\0") {
                    hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3);
                }
            }
            hash = (hash ^ 0xff).wrapping_mul(0x0100_0000_01b3);
        }
        format!("{TOOL}:{hash:016x}")
    }
}

#[cfg(target_os = "macos")]
const TOOL: &str = "seatbelt";
#[cfg(not(target_os = "macos"))]
const TOOL: &str = "bwrap";

pub(super) fn canonical(path: &Path) -> Result<PathBuf> {
    fs::canonicalize(path).with_context(|| format!("resolving {}", path.display()))
}

fn make_dir(path: &Path) -> Result<PathBuf> {
    fs::create_dir_all(path).with_context(|| format!("creating {}", path.display()))?;
    canonical(path)
}

/// An empty file when there is none; whatever is there is left alone.
fn make_file(path: &Path) -> Result<PathBuf> {
    if !path.exists() {
        fs::write(path, "").with_context(|| format!("creating {}", path.display()))?;
    }
    canonical(path)
}

/// What every sandbox shows read-only, whatever the run: the toolchain and the
/// system's own files. Only what exists on this host.
pub(super) fn system_set() -> Vec<PathBuf> {
    let roots: &[&str] = if cfg!(target_os = "macos") {
        &[
            "/System",
            "/usr",
            "/bin",
            "/sbin",
            "/Library",
            "/private/etc",
            "/private/var/db/timezone",
            "/dev",
            "/nix",
            "/opt/homebrew",
            "/Applications/Xcode.app",
            "/Library/Developer",
        ]
    } else {
        &[
            "/nix",
            "/usr",
            "/bin",
            "/sbin",
            "/lib",
            "/lib64",
            "/etc",
            "/sys",
            "/run/current-system",
            "/run/wrappers",
            "/run/opengl-driver",
            "/run/nscd",
            "/run/systemd/resolve",
        ]
    };
    roots
        .iter()
        .map(PathBuf::from)
        .filter(|path| path.symlink_metadata().is_ok())
        .collect()
}
