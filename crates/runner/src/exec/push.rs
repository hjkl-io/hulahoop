//! A push that keeps what GitHub's copy of the branch gained: a person who
//! pressed "Update branch" there added commits on top of the head
//! Hulahoop keeps, and a forced push of that head would remove them.

use super::*;

/// One push of a task's head to its branch.
pub(super) struct Push<'a> {
    pub hub: &'a dyn HostHub,
    pub token: &'a str,
    pub owner: &'a str,
    pub repo: &'a str,
    pub head: &'a str,
    pub branch: &'a str,
    /// Whether the pull request exists already, so the branch may be rewritten.
    pub existing: bool,
}

/// Pushes the head, unless the pull request exists and GitHub's copy of its
/// branch holds commits on top of that head. Whether it pushed.
pub(super) fn push_keeping_published(repo_path: &Path, push: &Push<'_>) -> Result<bool> {
    if push.existing
        && Vcs::detect(repo_path)?
            .published_ahead(push.branch, push.head)
            .is_some()
    {
        tracing::info!(
            branch = push.branch,
            "the pull request's branch is ahead of the head; not pushing"
        );
        return Ok(false);
    }
    push_commit(repo_path, push)?;
    Ok(true)
}

/// Push one commit to a new branch. The token travels in the environment rather
/// than the command line, so it is not in `ps` while the push runs.
fn push_commit(repo_path: &Path, push: &Push<'_>) -> Result<()> {
    let Push { head, branch, .. } = push;
    let refspec = if push.existing {
        format!("+{head}:refs/heads/{branch}")
    } else {
        format!("{head}:refs/heads/{branch}")
    };
    let output = output_within(
        Command::new("git")
            .args(["push", &push.hub.push_url(push.owner, push.repo), &refspec])
            .current_dir(repo_path)
            .envs(push.hub.git_auth(push.token)),
        NETWORK_TIMEOUT,
    )
    .context("running git push")?;
    if !output.status.success() {
        bail!(
            "git could not push {branch}: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests;
