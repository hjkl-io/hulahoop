//! A repository on GitHub: the owner and name its remote gives, and the
//! tokens that reach it.

use super::*;
use base64::engine::general_purpose::STANDARD;

/// Environment that makes git and jj send the token, without it ever appearing in
/// `ps` or in a stored remote URL.
pub(super) fn git_auth(token: &str) -> Vec<(&'static str, String)> {
    use base64::Engine as _;
    let auth = STANDARD.encode(format!("x-access-token:{token}"));
    vec![
        ("GIT_TERMINAL_PROMPT", "0".to_string()),
        ("GIT_CONFIG_COUNT", "1".to_string()),
        (
            "GIT_CONFIG_KEY_0",
            "http.https://github.com/.extraheader".to_string(),
        ),
        ("GIT_CONFIG_VALUE_0", format!("Authorization: Basic {auth}")),
    ]
}

/// `git@github.com:owner/repo.git` and `https://github.com/owner/repo` name the
/// same repository; the API needs the two halves and refuses anything else.
pub(in crate::exec) fn github_remote(remote: &str) -> Result<(String, String)> {
    let trimmed = remote.trim().trim_end_matches(".git").trim_end_matches('/');
    let path = trimmed
        .strip_prefix("git@github.com:")
        .or_else(|| trimmed.strip_prefix("https://github.com/"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .context("pull requests are opened on github.com, and this remote is somewhere else")?;
    let mut parts = path.split('/');
    let owner = parts
        .next()
        .filter(|owner| !owner.is_empty())
        .context("the remote names no owner")?;
    let name = parts
        .next()
        .filter(|name| !name.is_empty())
        .context("the remote names no repository")?;
    Ok((owner.to_string(), name.to_string()))
}

/// The app JWT names the app; the installation token is what can push and open a
/// pull request for one particular repository.
pub(super) async fn installation_token(
    http: &reqwest::Client,
    jwt: &str,
    owner: &str,
    repo: &str,
) -> Result<String> {
    let response = http
        .get(format!(
            "{}/repos/{owner}/{repo}/installation",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt)
        .send()
        .await
        .context("asking github which installation covers this repository")?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "github would not name the installation for {owner}/{repo} ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    let installation = body["id"]
        .as_i64()
        .context("the installation response had no id")?;
    let response = http
        .post(format!(
            "{}/app/installations/{installation}/access_tokens",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt)
        .json(&json!({}))
        .send()
        .await
        .context("minting an installation token")?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "github refused an installation token ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    body["token"]
        .as_str()
        .map(str::to_string)
        .context("github minted no installation token")
}
