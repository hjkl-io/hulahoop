//! GitHub app credentials: the token the loop mints for an app, and the one
//! question the connections list asks about a stored key — can it sign?
//!
//! A GitHub app authenticates as itself with a short-lived RS256 JWT signed by
//! the app's private key; GitHub swaps that for an installation token.
//!
//! The pull request screen reads and writes as a person instead: [`Github`] is a
//! small REST client bound to one token and one API base, so a test can point it
//! at a fake GitHub on localhost.

mod app_token;
mod client;
mod client_checks;
mod client_comments;
mod client_issue_writes;
mod client_issues;
mod client_pulls;
mod commits;
mod hub;
mod installations;
mod kind;
mod permissions;
pub(crate) mod read;
pub(crate) mod releases;
mod tokens;
mod upkeep;

pub use app_token::{can_sign, mint_token, StoredApp};
pub use client::Github;
pub use installations::{
    fetch_slug, installation_ids, installations_at, list_repositories, GithubInstallation,
};
pub(crate) use kind::client;
pub use kind::GithubKind;
pub(crate) use permissions::level_rank;
pub use permissions::{check_permissions, missing_permission, GithubPermission, Needed, NEEDED};
pub use tokens::{
    agent_token_at, installation_token, installation_token_at, installation_token_by_id,
    split_remote, TokenScope,
};

pub const PROVIDER: &str = "github";

/// The GitHub API base URL this process talks to: `HULAHOOP_GITHUB_API` when
/// set, GitHub itself otherwise.
pub fn api_base() -> String {
    hulahoop_core::github_api()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
#[path = "github/tests/scoped_token_tests.rs"]
mod scoped_token_tests;

#[cfg(test)]
#[path = "github/tests/installation_tests.rs"]
mod installation_tests;

#[cfg(test)]
#[path = "github/tests/read_tests.rs"]
mod read_tests;

#[cfg(test)]
#[path = "github/tests/read_shapes_tests.rs"]
mod read_shapes_tests;

#[cfg(test)]
#[path = "github/tests/client_shapes_tests.rs"]
mod client_shapes_tests;

#[cfg(test)]
#[path = "github/tests/hub_tests.rs"]
mod hub_tests;

#[cfg(test)]
#[path = "github/tests/kind_tests.rs"]
mod kind_tests;

#[cfg(test)]
#[path = "github/tests/issues_tests.rs"]
mod issues_tests;

#[cfg(test)]
#[path = "github/tests/issue_writes_tests.rs"]
mod issue_writes_tests;
