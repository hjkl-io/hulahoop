//! A pull request's reviews: reading them, naming who still asks for changes,
//! and filing the reviewer's verdict. A refused or unreadable read is an
//! error, never an empty list: an empty list means nobody asks for changes.

use super::*;
use std::collections::BTreeMap;

/// The pull request's reviews, oldest first, as GitHub lists them.
async fn read_reviews(http: &reqwest::Client, at: PullAt<'_>) -> Result<Vec<Value>> {
    let PullAt {
        token,
        owner,
        repo,
        number,
    } = at;
    let response = http
        .get(format!(
            "{}/repos/{owner}/{repo}/pulls/{number}/reviews?per_page=100",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
        .send()
        .await
        .context("reading the reviews")?;
    let status = response.status();
    let answer: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "github refused the reviews ({status}): {}",
            answer["message"].as_str().unwrap_or("no reason given")
        );
    }
    match answer {
        Value::Array(reviews) => Ok(reviews),
        _ => bail!("github's reviews answer was not a list"),
    }
}

/// The people still asking for changes on the pull request. A resolved thread does
/// not clear the `CHANGES_REQUESTED` state, so this reads the latest review per
/// author and counts only those that are still the last word.
pub(super) async fn open_change_requests(
    http: &reqwest::Client,
    at: PullAt<'_>,
) -> Result<Vec<String>> {
    let reviews = read_reviews(http, at).await?;
    let mut latest: BTreeMap<String, String> = BTreeMap::new();
    for review in &reviews {
        let author = review["user"]["login"].as_str().unwrap_or("someone");
        let state = review["state"].as_str().unwrap_or("");
        if state == "COMMENTED" {
            continue;
        }
        latest.insert(author.to_string(), state.to_string());
    }
    Ok(latest
        .into_iter()
        .filter(|(_, state)| state == "CHANGES_REQUESTED")
        .map(|(author, _)| author)
        .collect())
}

/// A review the app cannot file on its own pull request still has to be visible,
/// so it is posted as a comment carrying the same verdict.
async fn comment_on_pull_request(http: &reqwest::Client, verdict: Verdict<'_>) -> Result<Value> {
    let Verdict {
        token,
        owner,
        repo,
        number,
        approved,
        body,
    } = verdict;
    let headline = if approved {
        "**Reviewer verdict: approved**"
    } else {
        "**Reviewer verdict: changes requested**"
    };
    let response = http
        .post(format!(
            "{}/repos/{owner}/{repo}/issues/{number}/comments",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
        .json(&json!({ "body": format!("{headline}\n\n{body}") }))
        .send()
        .await
        .context("posting the verdict as a comment")?;
    let status = response.status();
    let answer: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        bail!(
            "github refused the verdict comment ({status}): {}",
            answer["message"].as_str().unwrap_or("no reason given")
        );
    }
    Ok(json!({
        "number": number,
        "comment_id": answer["id"].as_i64(),
        "via": "comment",
    }))
}

/// The reviewer's verdict as a GitHub review, so the pull request carries who
/// approved it instead of appearing approved by nobody.
pub(super) async fn post_review(http: &reqwest::Client, verdict: Verdict<'_>) -> Result<Value> {
    let Verdict {
        token,
        owner,
        repo,
        number,
        approved,
        body,
    } = verdict;
    let event = if approved {
        "APPROVE"
    } else {
        "REQUEST_CHANGES"
    };
    let response = http
        .post(format!(
            "{}/repos/{owner}/{repo}/pulls/{number}/reviews",
            github_api()
        ))
        .header("accept", "application/vnd.github+json")
        .header("user-agent", "hulahoop")
        .bearer_auth(token)
        .json(&json!({ "event": event, "body": body }))
        .send()
        .await
        .context("posting the review")?;
    let status = response.status();
    let answer: Value = response.json().await.unwrap_or(Value::Null);
    if !status.is_success() {
        let detail = answer["errors"]
            .as_array()
            .map(|errors| {
                errors
                    .iter()
                    .filter_map(|error| {
                        // `errors` is an array of strings for a review refusal and an
                        // array of objects elsewhere, so accept both shapes.
                        error
                            .as_str()
                            .or_else(|| error["message"].as_str())
                            .map(str::to_string)
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            })
            .filter(|text| !text.is_empty())
            .or_else(|| answer["message"].as_str().map(str::to_string))
            .unwrap_or_else(|| "no reason given".to_string());
        // GitHub refuses a review on a pull request the same identity opened, and
        // every branch here is pushed by the one app. The verdict still belongs on
        // the pull request, so it goes as a comment instead of vanishing.
        if detail.contains("your own pull request") {
            return comment_on_pull_request(http, verdict).await;
        }
        bail!("github refused the review ({status}): {detail}");
    }
    Ok(json!({
        "number": number,
        "review_id": answer["id"].as_i64(),
        "state": answer["state"].as_str(),
    }))
}
