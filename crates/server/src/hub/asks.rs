//! What a caller hands a hub: the review or the issue it writes and the use it
//! wants a token for. What a hub answers is in `types.rs`.

/// A review to submit on a pull request, with its line comments.
#[derive(Debug, Clone, Copy)]
pub struct NewReview<'a> {
    /// Whether the review approves; otherwise it requests changes.
    pub approve: bool,
    /// What the reviewer says about the whole pull request.
    pub note: Option<&'a str>,
    /// The comments on lines of the diff.
    pub comments: &'a [NewLineComment<'a>],
}

/// A comment to leave on one line of a pull request's diff.
#[derive(Debug, Clone, Copy)]
pub struct NewLineComment<'a> {
    /// The file it is on.
    pub path: &'a str,
    /// The line it is on.
    pub line: i64,
    /// `LEFT` or `RIGHT`, the side of the diff the line is on.
    pub side: &'a str,
    /// What the comment says.
    pub body: &'a str,
}

/// An issue to file.
#[derive(Debug, Clone, Copy)]
pub struct NewIssue<'a> {
    /// Its title.
    pub title: &'a str,
    /// Its text.
    pub body: &'a str,
    /// The number of the milestone to put it in.
    pub milestone: Option<i64>,
}

/// Why an issue is closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAs {
    /// Its work is done.
    Completed,
    /// Its work will not be done.
    NotPlanned,
}

/// What to change on an issue. `None` keeps a field as it is.
#[derive(Debug, Clone, Copy, Default)]
pub struct IssueChange<'a> {
    /// The new title.
    pub title: Option<&'a str>,
    /// The new text.
    pub body: Option<&'a str>,
    /// The number of the milestone to put it in; `Some(None)` takes it out of
    /// the one it is in.
    pub milestone: Option<Option<i64>>,
    /// Closes the issue, saying why. `None` keeps its state.
    pub close: Option<CloseAs>,
}

/// What a repository token is for, which decides how much it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenUse {
    /// The runner's clones, fetches and pushes.
    Clone,
    /// Everything Hulahoop's login may do on the repository.
    Repository,
    /// An agent's own reading: never a write.
    Agent,
}
