//! Everything that touches the repo: workspaces, bookmarks, diffs, rebases.
//! jj is the supported path; git is a fallback for repos without `.jj`.

use crate::sandbox::Confinement;
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Vcs {
    pub root: PathBuf,
    /// The sandbox every command runs in, for a checkout an agent has written.
    confine: Option<Confinement>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Jj,
    Git,
}

impl Vcs {
    pub fn detect(root: &Path) -> Result<Self> {
        if !root.exists() {
            bail!("repo path {} does not exist", root.display());
        }
        Ok(Vcs {
            root: root.to_path_buf(),
            confine: None,
        })
    }

    /// The same repository, with every command run inside `confine`. A checkout
    /// is what an agent writes, so what the runner reads from it (a config, a
    /// hook, a filter) must not run outside the sandbox.
    pub fn confined(mut self, confine: Option<Confinement>) -> Self {
        self.confine = confine;
        self
    }

    /// `program` with `args` in `cwd`: inside the sandbox when there is one.
    fn command(&self, cwd: &Path, program: &str, args: &[&str]) -> Result<Command> {
        if let Some(confine) = &self.confine {
            return confine.command(cwd, program, args);
        }
        let mut command = Command::new(program);
        command.args(args).current_dir(cwd);
        Ok(command)
    }

    pub fn kind(&self) -> Kind {
        if self.root.join(".jj").exists() || self.jj_ok() {
            Kind::Jj
        } else {
            Kind::Git
        }
    }

    fn jj_ok(&self) -> bool {
        self.run(&self.root, "jj", &["--version"]).is_ok()
    }

    fn run(&self, cwd: &Path, program: &str, args: &[&str]) -> Result<String> {
        let output = self
            .command(cwd, program, args)?
            .output()
            .with_context(|| format!("running {program} {args:?} in {}", cwd.display()))?;
        if !output.status.success() {
            bail!(
                "{program} {args:?} failed in {}: {}",
                cwd.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    /// A plain git repo has no bookmarks and no working-copy commit, so the
    /// runner colocates it once. This writes into the user's repo, which is why
    /// it is logged.
    pub fn ensure_vcs(&self) -> Result<Kind> {
        if self.root.join(".jj").exists() {
            return Ok(Kind::Jj);
        }
        if self.root.join(".git").exists() {
            tracing::info!(repo = %self.root.display(), "colocating a git repo with jj");
            self.run(&self.root, "jj", &["git", "init", "--colocate"])?;
            let _ = self.run(&self.root, "jj", &["bookmark", "create", "main", "-r", "@"]);
            return Ok(Kind::Jj);
        }
        bail!(
            "{} is not a jj or git repository. Hulahoop runs work in jj workspaces, so the repo needs version control before the loop starts.",
            self.root.display()
        )
    }

    pub fn fetch(&self) -> Result<()> {
        let fetch = |program: &str, args: &[&str]| -> Result<()> {
            let output = output_within(
                Command::new(program).args(args).current_dir(&self.root),
                NETWORK_TIMEOUT,
            )
            .with_context(|| format!("running {program} {args:?} in {}", self.root.display()))?;
            if !output.status.success() {
                bail!(
                    "{program} {args:?} failed in {}: {}",
                    self.root.display(),
                    String::from_utf8_lossy(&output.stderr).trim()
                );
            }
            Ok(())
        };
        match self.kind() {
            Kind::Jj => {
                let _ = fetch("jj", &["git", "fetch"]);
                Ok(())
            }
            Kind::Git => fetch("git", &["fetch", "--all", "--prune"]),
        }
    }
}

/// A jj string literal: quoted, with backslashes and quotes escaped.
fn jj_string(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

mod carry;
mod exclude;
mod files;
pub mod history;
mod published;
mod reference;
mod revisions;
mod timeout;
mod unfinished;
mod workspaces;

pub use timeout::{output_within, NETWORK_TIMEOUT};

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "vcs/tests/carry_tests.rs"]
mod carry_tests;
