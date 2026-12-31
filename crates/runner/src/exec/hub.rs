//! The code hub as the runner uses it: what pushing, opening, reviewing and
//! watching a pull request need from the service that holds the repository.
//! The jobs call [`HostHub`]; [`host_hub`] picks the hub a spec names.

use super::*;
use async_trait::async_trait;

/// A pull request to open.
#[derive(Clone, Copy)]
pub(in crate::exec) struct NewPull<'a> {
    /// The credential to act with, as [`HostHub::credential`] gave it.
    pub(in crate::exec) token: &'a str,
    /// The repository's owner on the hub.
    pub(in crate::exec) owner: &'a str,
    /// The repository's name on the hub.
    pub(in crate::exec) repo: &'a str,
    /// The branch that holds the change.
    pub(in crate::exec) branch: &'a str,
    /// The branch the change is for.
    pub(in crate::exec) base: &'a str,
    /// The pull request's title.
    pub(in crate::exec) title: &'a str,
    /// The pull request's description.
    pub(in crate::exec) body: &'a str,
}

/// The new title and description of an open pull request.
#[derive(Clone, Copy)]
pub(in crate::exec) struct PullText<'a> {
    /// The credential to act with.
    pub(in crate::exec) token: &'a str,
    /// The repository's owner on the hub.
    pub(in crate::exec) owner: &'a str,
    /// The repository's name on the hub.
    pub(in crate::exec) repo: &'a str,
    /// The pull request's number.
    pub(in crate::exec) number: i64,
    /// The title it gets.
    pub(in crate::exec) title: &'a str,
    /// The description it gets.
    pub(in crate::exec) body: &'a str,
}

/// The reviewer's verdict on a pull request.
#[derive(Clone, Copy)]
pub(in crate::exec) struct Verdict<'a> {
    /// The credential to act with.
    pub(in crate::exec) token: &'a str,
    /// The repository's owner on the hub.
    pub(in crate::exec) owner: &'a str,
    /// The repository's name on the hub.
    pub(in crate::exec) repo: &'a str,
    /// The pull request's number.
    pub(in crate::exec) number: i64,
    /// Whether the reviewer approved; otherwise it asks for changes.
    pub(in crate::exec) approved: bool,
    /// What the reviewer wrote.
    pub(in crate::exec) body: &'a str,
}

/// The commit whose checks are read.
#[derive(Clone, Copy)]
pub(in crate::exec) struct Head<'a> {
    /// The credential to read with.
    pub(in crate::exec) token: &'a str,
    /// The repository's owner on the hub.
    pub(in crate::exec) owner: &'a str,
    /// The repository's name on the hub.
    pub(in crate::exec) repo: &'a str,
    /// The commit's hash.
    pub(in crate::exec) sha: &'a str,
}

/// The pull request whose reviews are read.
#[derive(Clone, Copy)]
pub(in crate::exec) struct PullAt<'a> {
    /// The credential to read with.
    pub(in crate::exec) token: &'a str,
    /// The repository's owner on the hub.
    pub(in crate::exec) owner: &'a str,
    /// The repository's name on the hub.
    pub(in crate::exec) repo: &'a str,
    /// The pull request's number.
    pub(in crate::exec) number: i64,
}

/// The checks on a commit, as one read found them.
pub(in crate::exec) struct ChecksSeen {
    /// How many checks there are. None may mean they have not started yet.
    pub(in crate::exec) total: usize,
    /// How many have not finished.
    pub(in crate::exec) pending: usize,
    /// The names of those that failed.
    pub(in crate::exec) failing: Vec<String>,
}

/// What the runner needs from a code hub. The jobs are the same for every
/// hub; the addresses, credentials and requests are the hub's own.
#[async_trait]
pub(in crate::exec) trait HostHub: Send + Sync {
    /// The owner and name a remote URL gives; an error when the remote is not
    /// on this hub.
    fn repo(&self, remote: &str) -> Result<(String, String)>;
    /// Environment that makes git and jj send the token to this hub.
    fn git_auth(&self, token: &str) -> Vec<(&'static str, String)>;
    /// The URL a branch is pushed to.
    fn push_url(&self, owner: &str, repo: &str) -> String;
    /// The page of a pull request, for a person to open.
    fn pull_url(&self, owner: &str, repo: &str, number: i64) -> String;
    /// The variables that let an agent's tools use the token on this hub.
    fn agent_env(&self, token: &str) -> Vec<(String, String)>;
    /// Swaps the grant a job was given for a credential on one repository.
    async fn credential(
        &self,
        http: &reqwest::Client,
        grant: &str,
        owner: &str,
        repo: &str,
    ) -> Result<String>;
    /// Opens a pull request; its URL and number.
    async fn open_pull(&self, http: &reqwest::Client, pull: NewPull<'_>) -> Result<(String, i64)>;
    /// Replaces an open pull request's title and description.
    async fn update_pull(&self, http: &reqwest::Client, pull: PullText<'_>) -> Result<()>;
    /// Puts the reviewer's verdict on the pull request; the job's result,
    /// which says how it was filed.
    async fn post_verdict(&self, http: &reqwest::Client, verdict: Verdict<'_>) -> Result<Value>;
    /// The checks on a commit as they are now.
    async fn checks(&self, http: &reqwest::Client, at: Head<'_>) -> Result<ChecksSeen>;
    /// The people still asking for changes on the pull request.
    async fn change_requests(&self, http: &reqwest::Client, at: PullAt<'_>) -> Result<Vec<String>>;
}

/// The hub a spec names. One that names none is GitHub's: the spec of a run
/// without a repository holds `null`, and older servers send no `hub` at all.
pub(in crate::exec) fn host_hub(spec: &Value) -> Result<&'static dyn HostHub> {
    match &spec["hub"] {
        Value::Null => Ok(&Github),
        Value::String(name) if name == "github" => Ok(&Github),
        Value::String(name) => bail!("this runner does not know the hub `{name}`"),
        other => bail!("this runner does not know the hub `{other}`"),
    }
}
