//! [`Github`], the REST client bound to one token, and how a refusal becomes
//! a [`HubError`] that says when a rate limit lifts.

use super::read::{account_of, repo_info_of};
use crate::hub::{HubAccount, HubError, HubRepoInfo};
use anyhow::{anyhow, Result};
use reqwest::header::HeaderMap;

/// A REST client bound to one token and one API base. Every call answers with
/// GitHub's JSON, or with an error that carries GitHub's own reason, because the
/// person pressing Merge needs to read why GitHub refused, not that it did.
///
/// The token never appears in an error: only the method, the path and GitHub's
/// message do.
#[derive(Clone)]
pub struct Github {
    http: reqwest::Client,
    pub(super) base: String,
    token: String,
}

/// The full address of `path`: a path under the base, or an address of its own.
fn endpoint(base: &str, path: &str) -> String {
    if path.starts_with("http") {
        path.to_string()
    } else {
        format!("{base}{path}")
    }
}

/// When a refusal is a rate limit, the moment it lifts. GitHub signals a
/// secondary limit with `retry-after` and a primary one with
/// `x-ratelimit-remaining: 0` plus the reset time in epoch seconds.
fn rate_limited_until(
    status: reqwest::StatusCode,
    headers: &HeaderMap,
) -> Option<chrono::DateTime<chrono::Utc>> {
    if status != reqwest::StatusCode::FORBIDDEN && status != reqwest::StatusCode::TOO_MANY_REQUESTS
    {
        return None;
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|value| value.to_str().ok())
            .map(str::trim)
    };
    if let Some(seconds) = header("retry-after").and_then(|v| v.parse::<i64>().ok()) {
        return Some(chrono::Utc::now() + chrono::Duration::seconds(seconds.max(1)));
    }
    if header("x-ratelimit-remaining") == Some("0") {
        let reset = header("x-ratelimit-reset")
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|epoch| chrono::DateTime::from_timestamp(epoch, 0));
        return Some(reset.unwrap_or_else(|| chrono::Utc::now() + chrono::Duration::minutes(1)));
    }
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Some(chrono::Utc::now() + chrono::Duration::minutes(1));
    }
    None
}

/// Pages of 100 are GitHub's ceiling; thirty of them is GitHub's own cap on the
/// files of one pull request, so no listing here needs more.
pub(super) const PAGE_SIZE: usize = 100;
pub(super) const MAX_PAGES: usize = 30;

impl Github {
    /// A client for `token` that sends its requests through `http`, the
    /// server's shared connection pool.
    pub fn new(http: reqwest::Client, base: &str, token: &str) -> Self {
        Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            token: token.to_string(),
        }
    }

    pub(super) async fn send(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(&str, String)],
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value> {
        let mut request = self
            .http
            .request(method.clone(), endpoint(&self.base, path))
            .query(query)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28")
            .header("user-agent", "hulahoop")
            .bearer_auth(&self.token);
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(|error| {
            anyhow!(HubError {
                status: None,
                message: format!(
                    "GitHub could not be reached ({method} {path}): {}",
                    error.without_url()
                ),
                rate_limited_until: None,
            })
        })?;
        let status = response.status();
        let limited = rate_limited_until(status, response.headers());
        let text = response.text().await.unwrap_or_default();
        let value: serde_json::Value = if text.trim().is_empty() {
            serde_json::Value::Null
        } else {
            serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
        };
        if !status.is_success() {
            return Err(anyhow!(HubError {
                status: Some(status.as_u16()),
                message: format!(
                    "GitHub refused {method} {path} ({status}): {}",
                    reason(&value)
                ),
                rate_limited_until: limited,
            }));
        }
        Ok(value)
    }

    pub(super) async fn get(
        &self,
        path: &str,
        query: &[(&str, String)],
    ) -> Result<serde_json::Value> {
        self.send(reqwest::Method::GET, path, query, None).await
    }

    /// Every page of a listing, up to GitHub's own cap. `key` names the array in
    /// an envelope (`check_runs`); `None` means the response is the array.
    pub(super) async fn list(
        &self,
        path: &str,
        query: &[(&str, String)],
        key: Option<&str>,
        max_pages: usize,
    ) -> Result<Vec<serde_json::Value>> {
        let mut out = Vec::new();
        for page in 1..=max_pages {
            let mut paged = query.to_vec();
            paged.push(("per_page", PAGE_SIZE.to_string()));
            paged.push(("page", page.to_string()));
            let body = self.get(path, &paged).await?;
            let batch = match key {
                Some(key) => body[key].as_array().cloned().unwrap_or_default(),
                None => body.as_array().cloned().unwrap_or_default(),
            };
            let count = batch.len();
            out.extend(batch);
            if count < PAGE_SIZE {
                break;
            }
        }
        Ok(out)
    }

    /// Who the token belongs to.
    pub async fn user(&self) -> Result<HubAccount> {
        Ok(account_of(&self.get("/user", &[]).await?))
    }

    /// The repository as this token sees it: whether the person may push, and
    /// which merge methods the repository accepts.
    pub async fn repo(&self, owner: &str, repo: &str) -> Result<HubRepoInfo> {
        let answer = self.get(&format!("/repos/{owner}/{repo}"), &[]).await?;
        Ok(repo_info_of(&answer))
    }
}

/// GitHub's reason for a refusal: its `message`, plus the detail of each entry
/// in `errors` when it gave any.
fn reason(body: &serde_json::Value) -> String {
    let message = body["message"]
        .as_str()
        .unwrap_or("no reason given")
        .to_string();
    let details: Vec<String> = body["errors"]
        .as_array()
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| {
                    error
                        .as_str()
                        .map(str::to_string)
                        .or_else(|| error["message"].as_str().map(str::to_string))
                })
                .collect()
        })
        .unwrap_or_default();
    if details.is_empty() {
        message
    } else {
        format!("{message}: {}", details.join("; "))
    }
}
