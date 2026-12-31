//! The pull request jobs, the same for every hub: opening or updating the
//! task's pull request, putting the reviewer's verdict on it and watching its
//! checks.

use super::*;
use crate::exec::pull_text::pull_request_text;
use tokio::time;

/// How long the runner waits for the hub's checks before it reports a timeout, and
/// how often it asks.
const CHECK_WATCH_SECS: u64 = 45 * 60;

const CHECK_POLL_SECS: u64 = 20;

impl Executor {
    /// Pushes a run's head to its branch, then opens the pull request or
    /// refreshes the one that is open.
    pub(super) async fn job_open_pr(&self, repo_path: &Path, spec: &Value) -> Result<Value> {
        let hub = host_hub(spec)?;
        let pull = &spec["pull_request"];
        let run_id = pull["run_id"]
            .as_str()
            .context("a pull request job needs the run it is for")?
            .to_string();
        let remote = spec["remote_url"]
            .as_str()
            .context("this repository has no origin remote, so there is nothing to open a pull request against")?;
        let (owner, name) = hub.repo(remote)?;
        let jwt = pull["app_token"].as_str().context(
            "no GitHub app is stored, or its key cannot sign, so the loop cannot push as itself",
        )?;
        let head = pull["head_revision"]
            .as_str()
            .context("the run has no head revision to push")?;
        let branch = pull["branch"]
            .as_str()
            .context("the pull request job has no branch name")?
            .to_string();
        let base = spec["base_bookmark"].as_str().unwrap_or("main");

        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()?;
        let installation = hub.credential(&http, jwt, &owner, &name).await?;
        // A rework rewrites the head, so the branch is force-updated rather than
        // rejected; the pull request itself is the same one.
        let existing = pull["number"].as_i64();
        // The push reads the mirror while live runs of other tasks change it.
        let lock = mirror_lock(repo_path);
        let turn = lock.lock().await;
        push_keeping_published(
            repo_path,
            &Push {
                hub,
                token: &installation,
                owner: &owner,
                repo: &name,
                head,
                branch: &branch,
                existing: existing.is_some(),
            },
        )?;
        drop(turn);

        let (title, body) = pull_request_text(pull, &branch);
        if let Some(number) = existing {
            // The same pull request, with the new head and the story so far.
            hub.update_pull(
                &http,
                PullText {
                    token: &installation,
                    owner: &owner,
                    repo: &name,
                    number,
                    title: &title,
                    body: &body,
                },
            )
            .await?;
            return Ok(json!({
                "run_id": run_id,
                "pr_url": hub.pull_url(&owner, &name, number),
                "pr_number": number,
                "pr_branch": branch,
            }));
        }
        let (pr_url, pr_number) = hub
            .open_pull(
                &http,
                NewPull {
                    token: &installation,
                    owner: &owner,
                    repo: &name,
                    branch: &branch,
                    base,
                    title: &title,
                    body: &body,
                },
            )
            .await?;

        Ok(json!({
            "run_id": run_id,
            "pr_url": pr_url,
            "pr_number": pr_number,
            "pr_branch": branch,
        }))
    }
}

/// Puts the reviewer's verdict on the pull request, so it carries who approved
/// it instead of appearing approved by nobody.
pub(super) async fn job_review_pr(spec: &Value) -> Result<Value> {
    let hub = host_hub(spec)?;
    let pull = &spec["pull_request"];
    let number = pull["number"]
        .as_i64()
        .context("the review needs a pull request number")?;
    let token = pull["app_token"].as_str().context(
        "no GitHub app is stored, or its key cannot sign, so the loop cannot review as itself",
    )?;
    let remote = spec["remote_url"]
        .as_str()
        .context("this repository has no origin remote, so there is no pull request to review")?;
    let (owner, name) = hub.repo(remote)?;
    let verdict = pull["verdict"].as_str().unwrap_or("changes_requested");
    let body = pull["body"].as_str().unwrap_or("");
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let installation = hub.credential(&http, token, &owner, &name).await?;
    hub.post_verdict(
        &http,
        Verdict {
            token: &installation,
            owner: &owner,
            repo: &name,
            number,
            approved: verdict == "approved",
            body,
        },
    )
    .await
}

/// Polls the checks the hub runs on the head, and the reviews the team has left.
/// Ready means: every check concluded without a failure, and nobody is still
/// asking for changes.
pub(super) async fn job_watch_checks(spec: &Value) -> Result<Value> {
    let hub = host_hub(spec)?;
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
    let (owner, name) = hub.repo(remote)?;
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()?;
    let installation = hub.credential(&http, token, &owner, &name).await?;

    let at = PullAt {
        token: &installation,
        owner: &owner,
        repo: &name,
        number,
    };

    let deadline = Instant::now() + Duration::from_secs(CHECK_WATCH_SECS);
    loop {
        let seen = hub
            .checks(
                &http,
                Head {
                    token: &installation,
                    owner: &owner,
                    repo: &name,
                    sha: &sha,
                },
            )
            .await?;
        if !seen.failing.is_empty() {
            return Ok(json!({
                "sha": sha,
                "number": number,
                "conclusion": "failure",
                "failing": seen.failing,
                "change_requests": hub.change_requests(&http, at).await?,
            }));
        }
        if seen.pending == 0 && seen.total > 0 {
            let requests = hub.change_requests(&http, at).await?;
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
                "pending": seen.pending,
            }));
        }
        time::sleep(Duration::from_secs(CHECK_POLL_SECS)).await;
    }
}
