//! Installation tokens: one repository each, for the runner and for an agent.

use super::api_base;
use anyhow::{bail, Context, Result};

pub async fn installation_token_by_id(
    http: &reqwest::Client,
    jwt: &str,
    installation: i64,
) -> Result<String> {
    let response = http
        .post(format!(
            "{}/app/installations/{installation}/access_tokens",
            api_base()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt)
        .send()
        .await
        .context("minting an installation token")?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        bail!(
            "github would not mint a token for installation {installation} ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    body["token"]
        .as_str()
        .map(str::to_string)
        .context("the token response carried no token")
}

/// `owner/repo` out of a remote URL, so a run can ask for a token scoped to it.
pub fn split_remote(remote: &str) -> Option<(String, String)> {
    let trimmed = remote.trim().trim_end_matches('/').trim_end_matches(".git");
    let path = trimmed
        .strip_prefix("git@github.com:")
        .or_else(|| trimmed.strip_prefix("https://github.com/"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))?;
    let mut parts = path.splitn(2, '/');
    let owner = parts.next()?.to_string();
    let name = parts.next()?.to_string();
    if owner.is_empty() || name.is_empty() {
        return None;
    }
    Some((owner, name))
}

/// What an installation token may do. It is always limited to one repository;
/// `permissions` narrows it further, and `Null` keeps the installation's own.
#[derive(Debug, Clone)]
pub struct TokenScope {
    pub permissions: serde_json::Value,
}

impl TokenScope {
    /// What the runner clones, fetches and pushes with.
    pub fn clone() -> Self {
        Self {
            permissions: serde_json::json!({"contents": "write", "metadata": "read"}),
        }
    }

    /// One repository, with whatever the installation grants on it.
    pub fn repository() -> Self {
        Self {
            permissions: serde_json::Value::Null,
        }
    }

    fn body(&self, repo: &str) -> serde_json::Value {
        let mut body = serde_json::json!({ "repositories": [repo] });
        if !self.permissions.is_null() {
            body["permissions"] = self.permissions.clone();
        }
        body
    }
}

/// A token for one repository, with `scope`'s permissions. Narrowed on purpose:
/// a token that reaches every repository the app was installed on is a token
/// worth leaking.
pub async fn installation_token(
    http: &reqwest::Client,
    jwt: &str,
    owner: &str,
    repo: &str,
    scope: &TokenScope,
) -> Result<String> {
    installation_token_at(http, &api_base(), jwt, owner, repo, scope).await
}

/// [`installation_token`] against an explicit API base, so a caller that was
/// given its GitHub (the engine, a test) never falls back to the environment.
pub async fn installation_token_at(
    http: &reqwest::Client,
    base: &str,
    jwt: &str,
    owner: &str,
    repo: &str,
    scope: &TokenScope,
) -> Result<String> {
    mint_for_repository(http, base, jwt, owner, repo, Some(scope.body(repo))).await
}

/// What an agent may do with GitHub: read, never write. Checks, pull requests
/// and code scanning are the need; writing contents stays with the runner.
pub(super) const AGENT_PERMISSIONS: [&str; 8] = [
    "metadata",
    "contents",
    "pull_requests",
    "checks",
    "statuses",
    "issues",
    "security_events",
    "actions",
];

/// A read-only token for one repository, for the agent's `GITHUB_TOKEN`. GitHub
/// enforces the scope, so the request names it; a refusal (the app lacks one of
/// the read permissions) is an error, never a broader retry.
pub async fn agent_token_at(
    http: &reqwest::Client,
    base: &str,
    jwt: &str,
    owner: &str,
    repo: &str,
) -> Result<String> {
    let permissions: serde_json::Map<String, serde_json::Value> = AGENT_PERMISSIONS
        .iter()
        .map(|name| ((*name).to_string(), serde_json::json!("read")))
        .collect();
    let scope = serde_json::json!({ "repositories": [repo], "permissions": permissions });
    mint_for_repository(http, base, jwt, owner, repo, Some(scope)).await
}

/// Finds the installation covering `owner/repo` and asks for an access token,
/// with `scope` as the request body (none: the installation's full grant).
async fn mint_for_repository(
    http: &reqwest::Client,
    base: &str,
    jwt: &str,
    owner: &str,
    repo: &str,
    scope: Option<serde_json::Value>,
) -> Result<String> {
    let base = base.trim_end_matches('/');
    let response = http
        .get(format!("{base}/repos/{owner}/{repo}/installation"))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt)
        .send()
        .await
        .context("asking github for the installation that covers this repository")?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        bail!(
            "github has no installation covering {owner}/{repo} ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    let installation = body["id"]
        .as_i64()
        .context("the installation response carried no id")?;
    let mut request = http
        .post(format!(
            "{base}/app/installations/{installation}/access_tokens"
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt);
    if let Some(scope) = scope {
        request = request.json(&scope);
    }
    let response = request
        .send()
        .await
        .context("minting an installation token")?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        bail!(
            "github would not mint a token for {owner}/{repo} ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    body["token"]
        .as_str()
        .map(str::to_string)
        .context("the token response carried no token")
}
