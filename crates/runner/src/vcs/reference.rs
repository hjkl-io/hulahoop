//! The repository's reference copy: a workspace runs of the project read and never write.

use super::Vcs;
use anyhow::{bail, Context, Result};
use std::fs;
use std::path::Path;

/// The name of a mirror's reference-copy workspace.
const REFERENCE: &str = "reference";

impl Vcs {
    /// Puts the repository's reference copy at `dir` on `revision`: a workspace
    /// named `reference` that runs of the project read and never write. An
    /// existing copy is moved in place, so a sandbox bind of it never goes
    /// stale; whatever was written into it is abandoned with its working-copy
    /// commit. A copy that cannot be brought back clean is rebuilt.
    pub fn refresh_reference(&self, dir: &Path, revision: &str) -> Result<()> {
        let revision = self.resolve(revision)?;
        match self.move_reference(dir, &revision) {
            Ok(true) => return Ok(()),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, dir = %dir.display(), "rebuilding a reference copy");
            }
        }
        let _ = self.run(&self.root, "jj", &["workspace", "forget", REFERENCE]);
        if dir.exists() {
            fs::remove_dir_all(dir).with_context(|| format!("removing {}", dir.display()))?;
        }
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        self.run(
            &self.root,
            "jj",
            &[
                "workspace",
                "add",
                &dir.to_string_lossy(),
                "--name",
                REFERENCE,
                "-r",
                &revision,
            ],
        )?;
        Ok(())
    }

    /// Moves an existing reference copy onto `revision` and drops whatever it
    /// held. `false` when there is no copy to move.
    fn move_reference(&self, dir: &Path, revision: &str) -> Result<bool> {
        if !dir.join(".jj").exists() || !self.has_workspace(REFERENCE)? {
            return Ok(false);
        }
        let _ = self.run(dir, "jj", &["workspace", "update-stale"]);
        // Reading `@` snapshots a stray file into it, so abandoning `@` drops it.
        let previous = self.working_copy_revision(dir)?;
        let parent = self.run(
            dir,
            "jj",
            &["log", "-r", "@-", "--no-graph", "-T", "commit_id"],
        )?;
        if parent.trim() == revision && self.working_copy_diff(dir)?.is_empty() {
            return Ok(true);
        }
        self.run(dir, "jj", &["new", revision])?;
        let _ = self.abandon(&previous);
        if !self.working_copy_diff(dir)?.is_empty() {
            self.run(dir, "jj", &["restore", "--from", revision])?;
            let left = self.working_copy_diff(dir)?;
            if !left.is_empty() {
                bail!(
                    "the reference copy still differs from its base: {}",
                    left.trim()
                );
            }
        }
        Ok(true)
    }

    /// Forgets the reference workspace and deletes its directory, once the
    /// repository's project is down to one repository.
    pub fn remove_reference(&self, dir: &Path) -> Result<()> {
        let _ = self.run(&self.root, "jj", &["workspace", "forget", REFERENCE]);
        if dir.exists() {
            fs::remove_dir_all(dir).with_context(|| format!("removing {}", dir.display()))?;
        }
        Ok(())
    }
}
