//! A run's confinement: its profile and the environment its commands share.

use super::profile::Profile;
use super::{sandbox_path, text, wrap};
use crate::environment;
use anyhow::Result;
use nix::unistd;
use std::io::Error;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs};

/// Variables passed through from the runner when it has them: where nix lives
/// (the host's own tools can live in its store too), the certificates and
/// proxies the network needs, the locale. Each environment adds its own.
const PASS_THROUGH: [&str; 11] = [
    "NIX_REMOTE",
    "NIX_SSL_CERT_FILE",
    "SSL_CERT_FILE",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "LANG",
    "TERM",
];

/// A run's profile and the environment its commands share: what the setup, the
/// formatter, the dev-shell evaluation and the runner's own jj and git run in.
#[derive(Debug, Clone)]
pub struct Confinement {
    profile: Profile,
    raw_path: String,
    home: PathBuf,
    pub(super) cache: Option<PathBuf>,
    /// The repository's recorded cache variables and their folders.
    pub(super) recorded_caches: Vec<(String, PathBuf)>,
}

impl Confinement {
    /// Confines to `profile`. The tools the runner runs inside it (`jj`,
    /// `git`, `sh` and every environment's own programs) are found on the
    /// runner's PATH and made readable.
    pub fn new(mut profile: Profile, home: &Path, cache: Option<&Path>) -> Self {
        let raw_path = env::var("PATH").unwrap_or_default();
        let programs = environment::footprints().flat_map(|footprint| footprint.programs.iter());
        for tool in ["jj", "git", "sh"].iter().chain(programs) {
            let _ = profile.with_program(tool, &raw_path);
        }
        Confinement {
            profile,
            raw_path,
            home: home.to_path_buf(),
            cache: cache.map(Path::to_path_buf),
            recorded_caches: Vec::new(),
        }
    }

    /// The PATH the dev shell gave, ahead of the runner's own.
    pub fn use_dev_shell_path(&mut self, dev_shell: &str) {
        self.raw_path = format!("{dev_shell}:{}", self.raw_path);
    }

    /// Resolves the harness against the PATH, makes what it needs readable, and
    /// returns the absolute program.
    pub fn with_program(&mut self, program: &str) -> Result<String> {
        self.profile.with_program(program, &self.raw_path)
    }

    /// Shows the sandbox `path`, read-only.
    pub fn read_also(&mut self, path: &Path) {
        if let Ok(path) = fs::canonicalize(path) {
            self.profile.read.push(path);
        }
    }

    pub fn fingerprint(&self) -> String {
        self.profile.fingerprint()
    }

    /// The environment of a command that is not the agent: no credentials, no
    /// task variables.
    pub fn env(&self) -> Vec<(String, String)> {
        let mut env = vec![("NO_COLOR".to_string(), "1".to_string())];
        self.apply(&mut env);
        env
    }

    /// Sets the variables that keep a run inside what it may write, over
    /// whatever `env` already holds.
    pub fn apply(&self, env: &mut Vec<(String, String)>) {
        self.apply_recorded_caches(env);
        let mut set = |key: &str, value: String| {
            env.retain(|(k, _)| k != key);
            env.push((key.to_string(), value));
        };
        set("PATH", sandbox_path(&self.raw_path, &self.profile));
        set("HOME", text(&self.home));
        set("TMPDIR", text(&self.profile.tmp));
        // What an environment keeps for a tree (such as the trees it trusts)
        // lives in the run's home: the shared one is not visible, and the
        // runner trusts the checkout there before it starts.
        set("XDG_DATA_HOME", text(&self.data_home()));
        if let Some(cache) = &self.cache {
            set("CARGO_HOME", text(&cache.join("cargo")));
            set("XDG_CACHE_HOME", text(&cache.join("xdg")));
            set("npm_config_cache", text(&cache.join("npm")));
            // pnpm reads its own prefix and ignores npm's. Without a store it
            // can write, it makes one in the checkout (`.pnpm-store`), where a
            // turn's commit picks it up: thousands of files in a pull request.
            set("npm_config_store_dir", text(&cache.join("pnpm-store")));
            set("pnpm_config_store_dir", text(&cache.join("pnpm-store")));
        }
        let own = environment::footprints().flat_map(|footprint| footprint.pass_through.iter());
        for key in PASS_THROUGH.iter().chain(own) {
            if let Ok(value) = env::var(key) {
                set(key, value);
            }
        }
    }

    /// The run's own XDG data home, inside its home.
    pub fn data_home(&self) -> PathBuf {
        self.home.join(".local/share")
    }

    /// `argv` inside the sandbox.
    pub fn wrap(&self, cwd: &Path, argv: &[String]) -> Result<Vec<String>> {
        wrap(&self.profile, cwd, argv)
    }

    /// A command for `program` inside the sandbox, in `cwd`, with the shared
    /// environment and nothing of the runner's, in a session of its own.
    pub fn command(&self, cwd: &Path, program: &str, args: &[&str]) -> Result<Command> {
        let mut argv = vec![program.to_string()];
        argv.extend(args.iter().map(|arg| arg.to_string()));
        let wrapped = self.wrap(cwd, &argv)?;
        let mut command = Command::new(&wrapped[0]);
        command
            .args(&wrapped[1..])
            .current_dir(cwd)
            .env_clear()
            .envs(self.env());
        #[cfg(unix)]
        own_session(&mut command);
        Ok(command)
    }
}

/// Starts `command` in a session of its own, so the process group id is its pid
/// (what cancel and timeout kill) and the runner's terminal is out of reach.
#[cfg(unix)]
pub fn own_session(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    // SAFETY: setsid is async-signal-safe, which is all `pre_exec` allows.
    unsafe {
        command.pre_exec(|| unistd::setsid().map(|_| ()).map_err(Error::from));
    }
}
