//! A task's checkout: a jj workspace of the repository, made, reused and removed.

use super::Vcs;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

impl Vcs {
    /// Puts a task's checkout on `revision`, with a fresh working-copy commit on
    /// top of it.
    ///
    /// A task keeps one checkout for all of its turns, so one that already exists
    /// and is still a workspace of this repository is reused: what the project
    /// built there (target/, node_modules, .venv) survives, and the next turn
    /// starts warm. Anything else in the way, a directory jj does not know or a
    /// workspace that cannot be brought back, is replaced by a new workspace.
    pub fn add_workspace(&self, checkout: &Path, revision: &str) -> Result<()> {
        let revision = self.resolve(revision)?;
        match self.reuse_workspace(checkout, &revision) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, checkout = %checkout.display(), "replacing a checkout that could not be reused");
            }
        }
        if let Some(parent) = checkout.parent() {
            fs::create_dir_all(parent)?;
        }
        if checkout.exists() {
            let _ = fs::remove_dir_all(checkout);
        }
        let name = workspace_name(checkout);
        let _ = self.run(&self.root, "jj", &["workspace", "forget", &name]);
        self.run(
            &self.root,
            "jj",
            &[
                "workspace",
                "add",
                &checkout.to_string_lossy(),
                "--name",
                &name,
                "-r",
                &revision,
            ],
        )?;
        Ok(())
    }

    /// Moves an existing checkout onto `revision` for a new turn. `false` when
    /// there is no workspace to reuse.
    ///
    /// The previous turn's working copy stays where it was: a published head
    /// keeps its bookmark, and whatever a crashed turn left uncommitted was
    /// snapshotted into that commit by jj, so none of it reaches the new turn.
    /// Only an empty leftover is abandoned, through the guarded [`Vcs::abandon`].
    ///
    /// Ignored files stay on disk between turns, and one of them can sit where
    /// the new start revision tracks a file: jj then skips that update and the
    /// stale file reads as a change of the new turn. A fresh turn has changed
    /// nothing, so its working copy is put back to the start revision's tree;
    /// one that still differs afterwards is an error, and the caller replaces
    /// the checkout.
    fn reuse_workspace(&self, checkout: &Path, revision: &str) -> Result<bool> {
        let name = workspace_name(checkout);
        if !checkout.join(".jj").exists() || !self.has_workspace(&name)? {
            return Ok(false);
        }
        // A turn that changed nothing abandons its working copy from the
        // repository root, which leaves this checkout stale until it is updated.
        let _ = self.run(checkout, "jj", &["workspace", "update-stale"]);
        let previous = self.working_copy_revision(checkout)?;
        self.run(checkout, "jj", &["new", revision])?;
        if previous != revision {
            let _ = self.abandon(&format!("{previous} & empty()"));
        }
        if !self.working_copy_diff(checkout)?.is_empty() {
            self.run(checkout, "jj", &["restore", "--from", revision])?;
            let left = self.working_copy_diff(checkout)?;
            if !left.is_empty() {
                bail!(
                    "the reused checkout still differs from its start revision: {}",
                    left.trim()
                );
            }
        }
        Ok(true)
    }

    /// What the checkout's working-copy commit changes, one path per line;
    /// empty when it changes nothing.
    pub(super) fn working_copy_diff(&self, checkout: &Path) -> Result<String> {
        let summary = self.run(checkout, "jj", &["diff", "-r", "@", "--summary"])?;
        Ok(summary.trim().to_string())
    }

    /// Whether the repository has a workspace by this name.
    pub(super) fn has_workspace(&self, name: &str) -> Result<bool> {
        let listed = self.run(
            &self.root,
            "jj",
            &["workspace", "list", "-T", "name ++ \"\\n\""],
        )?;
        Ok(listed.lines().any(|line| line.trim() == name))
    }

    /// Forgets a checkout's workspace in this repository and deletes its
    /// directory, once the task it belonged to is over.
    pub fn remove_workspace(&self, checkout: &Path) -> Result<()> {
        let name = workspace_name(checkout);
        let _ = self.run(&self.root, "jj", &["workspace", "forget", &name]);
        if checkout.exists() {
            fs::remove_dir_all(checkout)
                .with_context(|| format!("removing {}", checkout.display()))?;
        }
        Ok(())
    }
}

/// The name a checkout is registered under in the mirror. A task's checkout
/// directory is named after the task, so this is `issue-<task id>`.
fn workspace_name(checkout: &Path) -> String {
    let dir = checkout
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| "workspace".to_string());
    format!("issue-{dir}")
}
