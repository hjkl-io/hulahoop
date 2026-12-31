//! The task's pull request on GitHub: opening it and refreshing its title and
//! body.

use super::*;

/// The pull request already exists, so the change is a body and title refresh.
pub(super) async fn update_pull_request(http: &reqwest::Client, pull: PullText<'_>) -> Result<()> {
    let PullText {
        token,
        owner,
        repo,
        number,
        title,
        body,
    } = pull;
    let response = http
        .patch(format!(
            "{}/repos/{owner}/{repo}/pulls/{number}",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
        .json(&json!({ "title": title, "body": body }))
        .send()
        .await
        .context("updating the pull request")?;
    let status = response.status();
    if !status.is_success() {
        let answer: Value = response.json().await.unwrap_or(Value::Null);
        bail!(
            "github refused the pull request update ({status}): {}",
            answer["message"].as_str().unwrap_or("no reason given")
        );
    }
    Ok(())
}

/// Opens the pull request; its page and number.
pub(super) async fn open_pull_request(
    http: &reqwest::Client,
    pull: NewPull<'_>,
) -> Result<(String, i64)> {
    let NewPull {
        token,
        owner,
        repo,
        branch,
        base,
        title,
        body,
    } = pull;
    let response = http
        .post(format!("{}/repos/{owner}/{repo}/pulls", github_api()))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
        .json(&json!({
            "title": title,
            "head": branch,
            "base": base,
            "body": body,
        }))
        .send()
        .await
        .context("opening the pull request")?;
    let status = response.status();
    let answer: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "github refused the pull request ({status}): {}",
            answer["message"].as_str().unwrap_or("no reason given")
        );
    }
    let url = answer["html_url"]
        .as_str()
        .context("the pull request response had no url")?
        .to_string();
    let number = answer["number"].as_i64().unwrap_or_default();
    Ok((url, number))
}
