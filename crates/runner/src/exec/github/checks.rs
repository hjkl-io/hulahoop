//! The check runs on a commit, and which of them the check watch reports as
//! failing.

use super::*;
use hulahoop_core::checks::is_failing_conclusion;

/// The names of the check runs whose conclusion is a failing one.
fn failing_checks(runs: &[Value]) -> Vec<String> {
    runs.iter()
        .filter(|check| {
            check["conclusion"]
                .as_str()
                .is_some_and(is_failing_conclusion)
        })
        .filter_map(|check| check["name"].as_str().map(str::to_string))
        .collect()
}

/// The check runs on a commit as GitHub lists them now, counted.
pub(super) async fn check_runs(http: &reqwest::Client, at: Head<'_>) -> Result<ChecksSeen> {
    let Head {
        token,
        owner,
        repo,
        sha,
    } = at;
    let checks = http
        .get(format!(
            "{}/repos/{owner}/{repo}/commits/{sha}/check-runs?per_page=100",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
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
    Ok(ChecksSeen {
        total: runs.len(),
        pending,
        failing: failing_checks(&runs),
    })
}

#[cfg(test)]
mod tests;
