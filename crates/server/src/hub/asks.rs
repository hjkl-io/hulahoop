//! What a caller hands a hub: the review it writes and the use it wants a
//! token for. What a hub answers is in `types.rs`.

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
