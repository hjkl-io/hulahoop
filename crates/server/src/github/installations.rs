//! What the App can reach: its slug, its installations and their repositories.

use super::api_base;
use super::permissions::{check_permissions, GithubPermission};
use super::tokens::installation_token_by_id;
use anyhow::{bail, Context, Result};
use std::collections::BTreeSet;

/// The app's own record, which is how the slug behind the bot login is learned.
///
/// Asking GitHub beats deriving it from the name: the slug is what the name became
/// after collisions, and only the slug makes a commit show up as `<slug>[bot]`.
pub async fn fetch_slug(http: &reqwest::Client, jwt: &str) -> Result<String> {
    let response = http
        .get(format!("{}/app", api_base()))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(jwt)
        .send()
        .await
        .context("asking github which app this key belongs to")?;
    let status = response.status();
    let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        bail!(
            "github did not accept the app id and key together ({status}): {}",
            body["message"].as_str().unwrap_or("no reason given")
        );
    }
    body["slug"]
        .as_str()
        .map(str::to_string)
        .context("the app response carried no slug")
}

/// A repository the installed app can reach, as GitHub describes it. Enough to
/// attach it to a project without a local checkout.
#[derive(Debug, Clone, serde::Serialize, async_graphql::SimpleObject)]
pub struct GithubRepo {
    pub full_name: String,
    pub name: String,
    pub owner: String,
    pub private: bool,
    pub archived: bool,
    pub default_branch: String,
    pub clone_url: String,
}

/// Everything the installation can reach, in one listing.
///
/// `GET /installation/repositories` needs the app JWT: the installation token is
/// already narrowed to one repository, so it cannot answer this question. The
/// endpoint needs `Metadata: read`, which every app has whether it asks or not.
pub async fn list_repositories(http: &reqwest::Client, jwt: &str) -> Result<Vec<GithubRepo>> {
    // A JWT can read the app, its installations and nothing else: the repository
    // list hangs off an installation token. So: installations, then their repos.
    let installations = installation_ids(http, jwt).await?;
    if installations.is_empty() {
        bail!(
            "the GitHub app is not installed anywhere yet, so it can reach no repositories. Install it on the account or organisation that holds them (Settings → GitHub Apps → Install)."
        );
    }
    let mut out: Vec<GithubRepo> = Vec::new();
    let mut seen = BTreeSet::new();
    for installation in installations {
        let token = installation_token_by_id(http, jwt, installation).await?;
        for page in 1..=20 {
            let response = http
                .get(format!("{}/installation/repositories", api_base()))
                .query(&[("per_page", "100"), ("page", &page.to_string())])
                .header("accept", "application/vnd.github+json")
                .header("user-agent", "hulahoop")
                .bearer_auth(&token)
                .send()
                .await
                .context("asking github which repositories the installation can reach")?;
            let status = response.status();
            let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
            if !status.is_success() {
                bail!(
                    "github would not list the installation's repositories ({status}): {}",
                    body["message"].as_str().unwrap_or("no reason given")
                );
            }
            let batch = body["repositories"].as_array().cloned().unwrap_or_default();
            let count = batch.len();
            for entry in batch {
                let full_name = entry["full_name"].as_str().unwrap_or_default().to_string();
                if full_name.is_empty() || !seen.insert(full_name.clone()) {
                    continue;
                }
                out.push(GithubRepo {
                    full_name,
                    name: entry["name"].as_str().unwrap_or_default().to_string(),
                    owner: entry["owner"]["login"]
                        .as_str()
                        .unwrap_or_default()
                        .to_string(),
                    private: entry["private"].as_bool().unwrap_or(false),
                    archived: entry["archived"].as_bool().unwrap_or(false),
                    default_branch: entry["default_branch"]
                        .as_str()
                        .unwrap_or("main")
                        .to_string(),
                    clone_url: entry["clone_url"].as_str().unwrap_or_default().to_string(),
                });
            }
            if count < 100 {
                break;
            }
        }
    }
    out.sort_by(|a, b| a.full_name.cmp(&b.full_name));
    Ok(out)
}

/// The installations this app has. One per account or organisation it was installed
/// on, which is why a repository list has to be assembled from several tokens.
pub async fn installation_ids(http: &reqwest::Client, jwt: &str) -> Result<Vec<i64>> {
    let mut ids = Vec::new();
    for page in 1..=10 {
        let response = http
            .get(format!("{}/app/installations", api_base()))
            .query(&[("per_page", "100"), ("page", &page.to_string())])
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "hulahoop")
            .bearer_auth(jwt)
            .send()
            .await
            .context("asking github where this app is installed")?;
        let status = response.status();
        let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
        if !status.is_success() {
            bail!(
                "github would not list the app's installations ({status}): {}",
                body["message"].as_str().unwrap_or("no reason given")
            );
        }
        let batch = body.as_array().cloned().unwrap_or_default();
        let count = batch.len();
        for entry in batch {
            if let Some(id) = entry["id"].as_i64() {
                ids.push(id);
            }
        }
        if count < 100 {
            break;
        }
    }
    Ok(ids)
}

/// One installation of the app, with what it grants against [`NEEDED`].
#[derive(Debug, Clone, serde::Serialize, async_graphql::SimpleObject)]
pub struct GithubInstallation {
    /// GitHub's numeric id as a string: it can outgrow GraphQL's `Int`.
    pub id: String,
    pub account: String,
    pub account_type: String,
    pub all_repositories: bool,
    pub suspended: bool,
    pub permissions: Vec<GithubPermission>,
}

fn installation_from(entry: &serde_json::Value) -> GithubInstallation {
    let id = match &entry["id"] {
        serde_json::Value::Number(n) => n.to_string(),
        other => other.as_str().unwrap_or_default().to_string(),
    };
    GithubInstallation {
        id,
        account: entry["account"]["login"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        account_type: entry["account"]["type"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
        all_repositories: entry["repository_selection"].as_str() == Some("all"),
        suspended: !entry["suspended_at"].is_null(),
        permissions: check_permissions(&entry["permissions"]),
    }
}

/// The app's installations with their grants, from `GET {base}/app/installations`.
pub async fn installations_at(
    http: &reqwest::Client,
    base: &str,
    jwt: &str,
) -> Result<Vec<GithubInstallation>> {
    let mut out = Vec::new();
    for page in 1..=10 {
        let response = http
            .get(format!("{base}/app/installations"))
            .query(&[("per_page", "100"), ("page", &page.to_string())])
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "hulahoop")
            .bearer_auth(jwt)
            .send()
            .await
            .context("asking github where this app is installed")?;
        let status = response.status();
        let body: serde_json::Value = response.json().await.unwrap_or(serde_json::Value::Null);
        if !status.is_success() {
            bail!(
                "github would not list the app's installations ({status}): {}",
                body["message"].as_str().unwrap_or("no reason given")
            );
        }
        let batch = body.as_array().cloned().unwrap_or_default();
        out.extend(batch.iter().map(installation_from));
        if batch.len() < 100 {
            break;
        }
    }
    Ok(out)
}
