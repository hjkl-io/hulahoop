//! Watching the checks GitHub runs on a pull request's head.

use super::*;
use tokio::time;

/// How long the runner waits for GitHub's checks before it reports a timeout, and
/// how often it asks.
pub(super) const CHECK_WATCH_SECS: u64 = 45 * 60;

pub(super) const CHECK_POLL_SECS: u64 = 20;

/// Polls the checks GitHub runs on the head, and the reviews the team has left.
/// Ready means: every check concluded without a failure, and nobody is still
/// asking for changes.
pub(in crate::exec) async fn job_watch_checks(spec: &Value) -> Result<Value> {
    let pull = &spec["pull_request"];
    let number = pull["number"]
        .as_i64()
        .context("watching checks needs a pull request number")?;
    let sha = pull["sha"]
        .as_str()
        .filter(|sha| !sha.is_empty())
        .context("watching checks needs the head revision")?
        .to_string();
    let token = pull["app_token"].as_str().context(
        "no GitHub app is stored, or its key cannot sign, so the loop cannot read the checks",
    )?;
    let remote = spec["remote_url"]
        .as_str()
        .context("this repository has no origin remote, so there are no checks to read")?;
    let (owner, name) = github_remote(remote)?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let installation = installation_token(&http, token, &owner, &name).await?;

    let deadline = Instant::now() + Duration::from_secs(CHECK_WATCH_SECS);
    loop {
        let checks = http
            .get(format!(
                "{}/repos/{owner}/{name}/commits/{sha}/check-runs?per_page=100",
                github_api()
            ))
            .header("accept", "application/vnd.github+json")
            .header("user-agent", "hulahoop")
            .bearer_auth(&installation)
            .send()
            .await
            .context("reading the check runs")?;
        let status = checks.status();
        let answer: Value = checks.json().await.unwrap_or(Value::Null);
        if !status.is_success() {
            bail!(
                "github refused the check runs ({status}): {}",
                answer["message"].as_str().unwrap_or("no reason given")
            );
        }
        let runs = answer["check_runs"].as_array().cloned().unwrap_or_default();
        let pending = runs
            .iter()
            .filter(|check| check["status"].as_str() != Some("completed"))
            .count();
        let failing = failing_checks(&runs);
        if !failing.is_empty() {
            return Ok(json!({
                "sha": sha,
                "number": number,
                "conclusion": "failure",
                "failing": failing,
                "change_requests": open_change_requests(&http, &installation, &owner, &name, number).await?,
            }));
        }
        if pending == 0 && !runs.is_empty() {
            let requests =
                open_change_requests(&http, &installation, &owner, &name, number).await?;
            if requests.is_empty() {
                return Ok(json!({
                    "sha": sha,
                    "number": number,
                    "conclusion": "success",
                    "failing": Vec::<String>::new(),
                    "change_requests": Vec::<String>::new(),
                }));
            }
            return Ok(json!({
                "sha": sha,
                "number": number,
                "conclusion": "changes requested",
                "failing": Vec::<String>::new(),
                "change_requests": requests,
            }));
        }
        if Instant::now() > deadline {
            return Ok(json!({
                "sha": sha,
                "number": number,
                "conclusion": "timeout",
                "failing": Vec::<String>::new(),
                "change_requests": Vec::<String>::new(),
                "pending": pending,
            }));
        }
        time::sleep(Duration::from_secs(CHECK_POLL_SECS)).await;
    }
}
