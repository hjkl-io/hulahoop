//! The shapes a hub's pull requests and reviews are read into. Structure is
//! typed; the words the app already receives (states, timestamps) stay the
//! hub's own text.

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
