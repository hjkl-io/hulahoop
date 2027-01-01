//! Revisions and bookmarks: resolving them, moving them, and what a revision holds, changes and descends from.

use super::{jj_string, Vcs};
use anyhow::{anyhow, bail, Context, Result};
use std::path::Path;

impl Vcs {
    /// The text of `path` at `revision`, read from the repository's store;
    /// empty when the revision has no such file.
    pub fn file_at(&self, revision: &str, path: &str) -> Result<String> {
        let fileset = format!("root-file:{}", jj_string(path));
        self.run(
            &self.root,
            "jj",
            &["file", "show", "-r", revision, &fileset],
        )
    }

    /// The first of `candidates` that names a revision in this repository,
    /// resolved to its commit id. A task that was in flight when its repository
    /// moved to a fresh mirror may name a revision the mirror never had; its
    /// bookmark on the remote, or the repository's base there, still does.
    pub fn resolve_first(&self, candidates: &[String]) -> Result<String> {
        let mut tried = Vec::new();
        for candidate in candidates.iter().map(|c| c.trim()) {
            if candidate.is_empty() || tried.contains(&candidate) {
                continue;
            }
            tried.push(candidate);
            if let Ok(commit) = self.resolve(candidate) {
                if !commit.is_empty() {
                    return Ok(commit);
                }
            }
        }
        bail!(
            "none of {} exists in the repository, so the turn has nothing to start from",
            tried.join(", ")
        )
    }

    /// Bookmarks are the only handles that survive a rebase, so every revision
    /// the server stores is resolved from one.
    pub fn resolve(&self, revision: &str) -> Result<String> {
        if revision.trim().is_empty() {
            return Ok("@".to_string());
        }
        let output = self.run(
            &self.root,
            "jj",
            &["log", "-r", revision, "--no-graph", "-T", "commit_id"],
        )?;
        Ok(output.trim().to_string())
    }

    /// The bookmark for a working copy inside a checkout. `@` means "the working
    /// copy of the directory I am run in", so this has to run there: resolving `@`
    /// in the repo root would bookmark the user's own tree.
    /// Give the working-copy commit an author. A commit inherits the identity of
    /// whoever created it, so a checkout made by the runner would otherwise
    /// credit every agent's work to the machine.
    /// The identity on the checkout's working-copy commit, as `jj` reports it.
    pub fn working_copy_author(&self, checkout: &Path) -> Result<(String, String)> {
        let output = self.run(
            checkout,
            "jj",
            &[
                "log",
                "-r",
                "@",
                "--no-graph",
                "-T",
                "author.name() ++ \"\\n\" ++ author.email()",
            ],
        )?;
        let mut lines = output.lines();
        let name = lines.next().unwrap_or_default().trim().to_string();
        let email = lines.next().unwrap_or_default().trim().to_string();
        Ok((name, email))
    }

    /// Give the working-copy commit a message. jj refuses to push a commit that
    /// has none, and `jj log` is unreadable without it, so a run names its own.
    /// The same as `describe_here`, but the rewrite is
    /// recorded under the bot that owns the run. jj stamps the committer from the
    /// configured user on every rewrite, so describing a commit without this puts
    /// the developer back on it as committer.
    pub fn describe_as(
        &self,
        checkout: &Path,
        message: &str,
        name: &str,
        email: &str,
    ) -> Result<()> {
        let output = self
            .command(checkout, "jj", &["describe", "-m", message])?
            .env("JJ_USER", name)
            .env("JJ_EMAIL", email)
            .output()
            .context("running jj describe")?;
        if !output.status.success() {
            bail!(
                "jj describe failed in {}: {}",
                checkout.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }

    pub fn set_working_copy_author(&self, checkout: &Path, name: &str, email: &str) -> Result<()> {
        let output = self
            .command(checkout, "jj", &["metaedit", "--update-author"])?
            .env("JJ_USER", name)
            .env("JJ_EMAIL", email)
            .output()
            .with_context(|| format!("running jj metaedit in {}", checkout.display()))?;
        if !output.status.success() {
            bail!(
                "jj metaedit --update-author failed in {}: {}",
                checkout.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        Ok(())
    }

    /// Points `name` at the working-copy commit of `checkout`, backwards too.
    pub fn set_bookmark_here(&self, checkout: &Path, name: &str) -> Result<()> {
        self.run(
            checkout,
            "jj",
            &["bookmark", "set", name, "-r", "@", "--allow-backwards"],
        )?;
        Ok(())
    }

    /// Points `name` at `revision` in the mirror, backwards too, and returns the
    /// commit it resolved to. When jj refuses the bookmark, its message is the
    /// error.
    pub fn set_bookmark(&self, name: &str, revision: &str) -> Result<String> {
        let resolved = self.resolve(revision)?;
        self.run(
            &self.root,
            "jj",
            &[
                "bookmark",
                "set",
                name,
                "-r",
                &resolved,
                "--allow-backwards",
            ],
        )?;
        Ok(resolved)
    }

    pub fn working_copy_revision(&self, checkout: &Path) -> Result<String> {
        let output = self.run(
            checkout,
            "jj",
            &["log", "-r", "@", "--no-graph", "-T", "commit_id"],
        )?;
        Ok(output.trim().to_string())
    }

    /// The diff the human reviews, as a patch. `--from` is the base bookmark the
    /// run branched from, so a rebase elsewhere cannot change what it means.
    pub fn diff_from(&self, checkout: &Path, base: &str) -> Result<String> {
        let resolved = self.resolve(base)?;
        let output = self
            .command(checkout, "jj", &["diff", "--from", &resolved, "--git"])?
            .output()
            .with_context(|| format!("running jj diff in {}", checkout.display()))?;
        if !output.status.success() {
            return Err(anyhow!(
                "jj diff failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).to_string())
    }

    pub fn changed_paths(&self, checkout: &Path, base: &str) -> Result<Vec<String>> {
        let resolved = self.resolve(base)?;
        let output = self.run(
            checkout,
            "jj",
            &["diff", "--from", &resolved, "--name-only"],
        )?;
        Ok(output
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_string)
            .collect())
    }

    /// The newest revision of a base bookmark. The remote's copy wins whenever
    /// there is one: a pull request is measured against it, and a local bookmark
    /// ahead of it would drag somebody's unpushed commits under the task's work.
    /// A repository without a remote has only the local bookmark.
    pub fn newest_base(&self, bookmark: &str) -> Option<String> {
        let name = jj_string(bookmark);
        self.single_commit(&format!("remote_bookmarks(exact:{name}, exact:\"origin\")"))
            .or_else(|| self.single_commit(&format!("bookmarks(exact:{name})")))
    }

    /// The one commit a revset names, or nothing when it names none or several
    /// (a conflicted bookmark points at more than one).
    pub(super) fn single_commit(&self, revset: &str) -> Option<String> {
        let output = self
            .run(
                &self.root,
                "jj",
                &[
                    "log",
                    "-r",
                    &format!("present({revset})"),
                    "--no-graph",
                    "-T",
                    "commit_id ++ \"\\n\"",
                ],
            )
            .ok()?;
        let ids: Vec<&str> = output
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        match ids.as_slice() {
            [one] => Some(one.to_string()),
            _ => None,
        }
    }

    pub(super) fn is_ancestor(&self, ancestor: &str, of: &str) -> bool {
        self.run(
            &self.root,
            "jj",
            &[
                "log",
                "-r",
                &format!("{ancestor} & ::{of}"),
                "--no-graph",
                "-T",
                "commit_id",
            ],
        )
        .map(|out| !out.trim().is_empty())
        .unwrap_or(false)
    }

    /// Moves a bookmark forward to `revision`. jj refuses to move one backwards
    /// or sideways without being told to, and that refusal is kept: landing a
    /// merge must never drop work the bookmark already carries.
    pub fn advance_bookmark(&self, name: &str, revision: &str) -> Result<String> {
        let resolved = self.resolve(revision)?;
        self.run(
            &self.root,
            "jj",
            &["bookmark", "set", name, "-r", &resolved],
        )?;
        Ok(resolved)
    }

    /// Whether `ancestor` comes strictly before `descendant` in history. A
    /// revision this repository does not have is an error.
    pub fn is_strict_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool> {
        let revset = format!("({ancestor}) & ::({descendant}) & ~({descendant})");
        let output = self.run(
            &self.root,
            "jj",
            &["log", "-r", &revset, "--no-graph", "-T", "commit_id"],
        )?;
        Ok(!output.trim().is_empty())
    }

    pub fn base_revision(&self, bookmark: &str) -> Result<Option<String>> {
        let output = self.run(
            &self.root,
            "jj",
            &["log", "-r", bookmark, "--no-graph", "-T", "commit_id"],
        );
        Ok(output
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty()))
    }
}
