//! Carrying a task's work onto the newest base, the conflicts that leaves, and abandoning what nobody needs.

use super::Vcs;
use anyhow::{bail, Context, Result};
use std::path::Path;

impl Vcs {
    /// Puts a task's work on top of the newest base, as one change in the
    /// checkout's working copy.
    ///
    /// Every turn used to start from the previous head, so a task that lived for a
    /// day drifted from `main` until its pull request conflicted, and the agent had
    /// to merge by hand, leaving commits marked as conflicted that jj refuses to
    /// push. The work is carried over as a tree instead: a merge of the base and the
    /// head gives the combined tree (conflicts recorded, not fatal), the working copy
    /// takes that tree on top of the base, and the merge stays as the turn's diff
    /// base so the agent is blamed only for what it changes next. The previous
    /// heads are left exactly as they were.
    ///
    /// `None` when the head already contains the base. On an error the checkout is
    /// put back on the head, so the turn runs as it always did.
    pub fn carry_onto(&self, checkout: &Path, head: &str, base: &str) -> Result<Option<Carried>> {
        let head = self.resolve(head)?;
        let base = self.resolve(base)?;
        if head == base || self.is_ancestor(&base, &head) {
            return Ok(None);
        }
        if self.is_ancestor(&head, &base) {
            // Nothing of the task's own is on the head yet: start on the base.
            self.run(checkout, "jj", &["new", &base])?;
            return Ok(Some(Carried {
                diff_base: base,
                merge: None,
                conflicts: Vec::new(),
            }));
        }
        let mut merge = None;
        let carried = (|| -> Result<Carried> {
            self.run(
                checkout,
                "jj",
                &["new", &base, &head, "-m", "hulahoop: carry onto base"],
            )?;
            let id = self.working_copy_revision(checkout)?;
            merge = Some(id.clone());
            self.run(checkout, "jj", &["new", &base])?;
            self.run(checkout, "jj", &["restore", "--from", &id])?;
            Ok(Carried {
                diff_base: id.clone(),
                merge: Some(id),
                conflicts: self.conflicted_paths(checkout)?,
            })
        })();
        match carried {
            Ok(carried) => Ok(Some(carried)),
            Err(error) => {
                let _ = self.run(checkout, "jj", &["new", &head]);
                if let Some(merge) = merge {
                    let _ = self.abandon(&merge);
                }
                Err(error)
            }
        }
    }

    /// Files the checkout's working copy still holds in conflict.
    pub fn conflicted_paths(&self, checkout: &Path) -> Result<Vec<String>> {
        let output = self
            .command(checkout, "jj", &["resolve", "--list"])?
            .output()
            .with_context(|| format!("running jj resolve --list in {}", checkout.display()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains("No conflicts") {
                return Ok(Vec::new());
            }
            bail!("jj resolve --list failed: {}", stderr.trim());
        }
        Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(conflict_path)
            .collect())
    }

    /// Abandons a commit nobody needs: the scaffolding merge of a carried turn, or
    /// the empty working copy a turn that changed nothing leaves behind. The revset
    /// refuses anything immutable or bookmarked, so a published head or `main`
    /// cannot go this way whatever the agent did to the checkout.
    pub fn abandon(&self, revision: &str) -> Result<()> {
        let guarded = format!("{revision} & mutable() & ~bookmarks() & ~remote_bookmarks()");
        self.run(
            &self.root,
            "jj",
            &["abandon", "--ignore-working-copy", "-r", &guarded],
        )?;
        Ok(())
    }
}

/// The path from one `jj resolve --list` line, `<path>    2-sided conflict`. A
/// path may contain spaces, so the description is cut off the end.
pub(super) fn conflict_path(line: &str) -> Option<String> {
    let line = line.trim_end();
    let cut = line.find("-sided conflict").map(|at| {
        line[..at]
            .trim_end_matches(|c: char| c.is_ascii_digit())
            .trim_end()
    });
    let path = cut.unwrap_or(line).trim();
    (!path.is_empty()).then(|| path.to_string())
}

/// What [`Vcs::carry_onto`] left in the checkout.
#[derive(Debug)]
pub struct Carried {
    /// The revision the turn's diff is measured from.
    pub diff_base: String,
    /// The scaffolding merge, abandoned once the turn is recorded.
    pub merge: Option<String>,
    /// Files still in conflict after the work moved onto the new base.
    pub conflicts: Vec<String>,
}
