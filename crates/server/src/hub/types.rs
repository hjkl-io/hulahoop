//! The shapes a hub's pull requests, reviews, checks, files, comments,
//! repositories and accounts are read into. Structure is typed; the words the
//! app already receives (states, timestamps) stay the hub's own text.

use async_graphql::SimpleObject;
use serde::Serialize;

/// A person or bot account on the hub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubUser {
    /// The account's handle, empty when the hub gave none.
    pub login: String,
    /// The picture's address, when the hub gave a non-empty one.
    pub avatar_url: Option<String>,
    /// Whether the account is a bot, which cannot be asked to review.
    pub bot: bool,
}

/// What the hub said about merging the pull request without a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictCheck {
    /// The answer did not carry the question at all, as in a listing.
    NotAsked,
    /// The hub is still working it out.
    Pending,
    /// The pull request merges cleanly.
    Clean,
    /// The pull request conflicts with its base.
    Conflicting,
}

/// A pull request as a hub reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubPull {
    /// The pull request's number in its repository; 0 when the hub gave none.
    pub number: i64,
    /// The title, empty when the hub gave none.
    pub title: String,
    /// Where a person opens the pull request.
    pub url: String,
    /// The description, when it holds any text.
    pub body: Option<String>,
    /// `open` or `closed`, empty when the hub gave none.
    pub state: String,
    /// Whether the pull request is a draft.
    pub draft: bool,
    /// Whether the pull request has been merged.
    pub merged: bool,
    /// When it was merged, in the hub's own RFC 3339 text.
    pub merged_at: Option<String>,
    /// When it was closed, in the hub's own text.
    pub closed_at: Option<String>,
    /// When it was opened, in the hub's own text.
    pub created_at: Option<String>,
    /// When it last changed, in the hub's own text.
    pub updated_at: Option<String>,
    /// The merge commit, or the test merge before one exists.
    pub merge_commit_sha: Option<String>,
    /// Who opened it.
    pub author: HubUser,
    /// The branch it brings in.
    pub head_ref: String,
    /// The commit at the tip of that branch, empty when the hub gave none.
    pub head_sha: String,
    /// The `owner/name` of the repository the head branch lives in.
    pub head_repo: Option<String>,
    /// The branch it merges into.
    pub base_ref: String,
    /// Lines added, when the answer carried line counts.
    pub additions: Option<i64>,
    /// Lines removed, when the answer carried line counts.
    pub deletions: Option<i64>,
    /// Files changed, when the answer carried line counts.
    pub changed_files: Option<i64>,
    /// Whether it merges without a conflict.
    pub conflicts: ConflictCheck,
    /// The logins of the people still asked to review.
    pub requested_reviewers: Vec<String>,
}

/// A submitted (or pending) review of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubReview {
    /// The reviewer's login, empty when the hub gave none.
    pub author: String,
    /// Whether the reviewer is a bot.
    pub bot: bool,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED`, `DISMISSED` or `PENDING`.
    pub state: String,
    /// The commit the review was made on.
    pub commit: Option<String>,
    /// What the reviewer wrote, when it holds any text.
    pub body: Option<String>,
    /// When it was submitted, in the hub's own text.
    pub submitted_at: Option<String>,
}

/// What the hub says about a pull request's merge.
#[derive(Debug, Clone)]
pub struct MergeState {
    /// Whether the pull request has been merged.
    pub merged: bool,
    /// The merge commit, when it is one the hub names in full enough.
    pub merge_commit_sha: Option<String>,
    /// When it was merged, in the hub's own text.
    pub merged_at: Option<String>,
    /// `open`, `closed`, or `unknown` when the hub gave none.
    pub state: String,
}

/// What every check on a commit adds up to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HubCi {
    /// Nothing reported on the commit.
    None,
    /// At least one check failed.
    Failing,
    /// Nothing failed and something is still going.
    Running,
    /// Everything finished and nothing failed.
    Passing,
}

/// The checks reported on one commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubChecks {
    /// What they add up to.
    pub state: HubCi,
    /// Each check, in the order the app shows them.
    pub checks: Vec<HubCheck>,
}

/// One check on a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubCheck {
    /// What its notes are asked for by, when it can have any.
    pub id: Option<i64>,
    /// The check's name, empty when the hub gave none.
    pub name: String,
    /// `queued`, `in_progress` or `completed`, empty when the hub gave none.
    pub status: String,
    /// How it finished, such as `success` or `failure`.
    pub conclusion: Option<String>,
    /// Where a person opens the check.
    pub url: Option<String>,
    /// The headline of its report.
    pub title: Option<String>,
    /// The text of its report.
    pub summary: Option<String>,
    /// How many line notes it left.
    pub notes: i64,
}

/// A file a pull request changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubFile {
    /// Where the file is now.
    pub path: String,
    /// Where it was, when it was renamed.
    pub previous_path: Option<String>,
    /// `added`, `removed`, `modified` or `renamed`.
    pub status: String,
    /// Lines added.
    pub additions: i64,
    /// Lines removed.
    pub deletions: i64,
    /// Unified hunks, when the hub sent any.
    pub patch: Option<String>,
}

/// A comment on a line of a pull request's diff.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubLineComment {
    /// The comment's id, prefixed with the hub's name.
    pub id: String,
    /// The file it is on.
    pub path: String,
    /// The line it is on; `None` once that line left the current diff.
    pub line: Option<i64>,
    /// `LEFT` or `RIGHT`, the side of the diff the line is on.
    pub side: String,
    /// What the author wrote.
    pub body: String,
    /// The author's login, empty when the hub gave none.
    pub author: String,
    /// When it was written, in the hub's own text.
    pub created_at: Option<String>,
}

/// A way to merge a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MergeHow {
    /// A merge commit.
    Merge,
    /// One commit holding every change.
    Squash,
    /// The commits replayed onto the base.
    Rebase,
}

/// What a repository says about itself to the token that asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubRepoInfo {
    /// The description, as the hub holds it.
    pub description: Option<String>,
    /// Whether the token may push; `None` when the hub did not say.
    pub can_push: Option<bool>,
    /// The ways to merge the repository accepts.
    pub merge_methods: Vec<MergeHow>,
}

/// The account a token belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubAccount {
    /// The account's handle, empty when the hub gave none.
    pub login: String,
    /// The person's name, when it holds any text.
    pub name: Option<String>,
    /// The picture's address, when the hub gave a non-empty one.
    pub avatar_url: Option<String>,
}

/// A CI run that failed, and the attempt that did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailedRun {
    /// What the run is read and run again by.
    pub id: i64,
    /// Which attempt of the run failed, counted from 1.
    pub attempt: i64,
}

/// A CI run as read on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CiRun {
    /// The latest attempt, counted from 1.
    pub attempt: i64,
    /// Whether that attempt has finished.
    pub completed: bool,
}

// The name and the doc comments here are served in the GraphQL schema, so
// this one keeps GitHub's name and its fields carry no comments.
/// A repository the installed app can reach, as GitHub describes it. Enough to
/// attach it to a project without a local checkout.
#[derive(Debug, Clone, Serialize, SimpleObject)]
#[graphql(name = "GithubRepo")]
pub struct HubRepo {
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub private: bool,
    pub archived: bool,
    pub default_branch: String,
    pub clone_url: String,
}
