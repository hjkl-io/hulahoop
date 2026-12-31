//! GitHub as the runner's code hub.

use super::checks::check_runs;
use super::pull_request::{open_pull_request, update_pull_request};
use super::repository::{self, github_remote, installation_token};
use super::reviews::{open_change_requests, post_review};
use super::*;
use async_trait::async_trait;

/// GitHub, reached as the app whose signed token a job carries.
pub(in crate::exec) struct Github;

#[async_trait]
impl HostHub for Github {
    fn repo(&self, remote: &str) -> Result<(String, String)> {
        github_remote(remote)
    }

    fn git_auth(&self, token: &str) -> Vec<(&'static str, String)> {
        repository::git_auth(token)
    }

    fn push_url(&self, owner: &str, repo: &str) -> String {
        format!("https://github.com/{owner}/{repo}.git")
    }

    fn pull_url(&self, owner: &str, repo: &str, number: i64) -> String {
        format!("https://github.com/{owner}/{repo}/pull/{number}")
    }

    fn agent_env(&self, token: &str) -> Vec<(String, String)> {
        vec![
            ("GITHUB_TOKEN".into(), token.to_string()),
            ("GH_TOKEN".into(), token.to_string()),
        ]
    }

    async fn credential(
        &self,
        http: &reqwest::Client,
        grant: &str,
        owner: &str,
        repo: &str,
    ) -> Result<String> {
        installation_token(http, grant, owner, repo).await
    }

    async fn open_pull(&self, http: &reqwest::Client, pull: NewPull<'_>) -> Result<(String, i64)> {
        open_pull_request(http, pull).await
    }

    async fn update_pull(&self, http: &reqwest::Client, pull: PullText<'_>) -> Result<()> {
        update_pull_request(http, pull).await
    }

    async fn post_verdict(&self, http: &reqwest::Client, verdict: Verdict<'_>) -> Result<Value> {
        post_review(http, verdict).await
    }

    async fn checks(&self, http: &reqwest::Client, at: Head<'_>) -> Result<ChecksSeen> {
        check_runs(http, at).await
    }

    async fn change_requests(&self, http: &reqwest::Client, at: PullAt<'_>) -> Result<Vec<String>> {
        open_change_requests(http, at).await
    }
}
