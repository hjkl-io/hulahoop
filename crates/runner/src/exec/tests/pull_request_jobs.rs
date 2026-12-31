//! What the jobs that open, update and review a pull request send to GitHub
//! and report to the server.

use super::concurrent_runs::{fake_server_with_status, posted_to, temp_root, Seen};
use super::{job_review_pr, Executor, TestEnv};
use crate::client::{Client, Connection};
use hulahoop_core::GITHUB_API_ENV;
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const REVIEWS: &str = "/repos/o/r/pulls/7/reviews";
const COMMENTS: &str = "/repos/o/r/issues/7/comments";

/// A GitHub that covers `o/r` and answers `path` with `answer`.
async fn github(test_env: &mut TestEnv, path: &'static str, answer: (u16, Value)) -> Seen {
    let (base, seen) = fake_server_with_status(move |asked, _| match asked {
        "/repos/o/r/installation" => (200, json!({ "id": 1 })),
        "/app/installations/1/access_tokens" => (201, json!({ "token": "t" })),
        COMMENTS => (201, json!({ "id": 9 })),
        asked if asked == path => answer.clone(),
        _ => (404, json!({ "message": "Not Found" })),
    })
    .await;
    test_env.set(GITHUB_API_ENV, base);
    seen
}

fn review_spec(verdict: &str) -> Value {
    json!({
        "hub": "github",
        "remote_url": "https://github.com/o/r.git",
        "pull_request": {
            "number": 7, "app_token": "jwt", "verdict": verdict, "body": "Reads well.",
        },
    })
}

#[tokio::test]
async fn a_verdict_is_filed_as_a_review() {
    for (verdict, event) in [
        ("approved", "APPROVE"),
        ("changes_requested", "REQUEST_CHANGES"),
    ] {
        let mut test_env = TestEnv::new().await;
        let answer = (200, json!({ "id": 5, "state": "FILED" }));
        let seen = github(&mut test_env, REVIEWS, answer).await;

        let result = job_review_pr(&review_spec(verdict)).await.unwrap();

        assert_eq!(
            result,
            json!({ "number": 7, "review_id": 5, "state": "FILED" })
        );
        assert_eq!(
            posted_to(&seen, REVIEWS),
            [json!({ "event": event, "body": "Reads well." })]
        );
        assert!(posted_to(&seen, COMMENTS).is_empty());
    }
}

/// GitHub refuses a review by the identity that opened the pull request.
#[tokio::test]
async fn a_review_of_its_own_pull_request_becomes_a_comment() {
    for (verdict, headline) in [
        ("approved", "**Reviewer verdict: approved**"),
        (
            "changes_requested",
            "**Reviewer verdict: changes requested**",
        ),
    ] {
        let mut test_env = TestEnv::new().await;
        let refusal = json!({ "errors": ["Can not approve your own pull request"] });
        let seen = github(&mut test_env, REVIEWS, (422, refusal)).await;

        let result = job_review_pr(&review_spec(verdict)).await.unwrap();

        assert_eq!(
            result,
            json!({ "number": 7, "comment_id": 9, "via": "comment" })
        );
        assert_eq!(
            posted_to(&seen, COMMENTS),
            [json!({ "body": format!("{headline}\n\nReads well.") })]
        );
    }
}

#[tokio::test]
async fn any_other_refused_review_fails_with_githubs_reason() {
    let mut test_env = TestEnv::new().await;
    let refusal = json!({ "errors": [{ "message": "Body is too long" }] });
    let seen = github(&mut test_env, REVIEWS, (422, refusal)).await;

    let error = job_review_pr(&review_spec("approved")).await.unwrap_err();

    let said = error.to_string();
    assert!(said.starts_with("github refused the review (422"), "{said}");
    assert!(said.ends_with("): Body is too long"), "{said}");
    assert!(posted_to(&seen, COMMENTS).is_empty());
}

fn run(dir: &Path, program: &str, args: &[&str]) -> String {
    let output = Command::new(program)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A mirror with one commit whose pushes to `o/r` on GitHub land in the bare
/// repository beside it, and that commit.
fn mirror(root: &Path) -> (PathBuf, PathBuf, String) {
    let (mirror, origin) = (root.join("mirror"), root.join("origin.git"));
    fs::create_dir_all(&mirror).unwrap();
    fs::create_dir_all(&origin).unwrap();
    run(&origin, "git", &["init", "-q", "--bare"]);
    run(&mirror, "git", &["init", "-q", "-b", "main"]);
    let commit = [
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "work",
    ];
    run(&mirror, "git", &commit);
    run(&mirror, "jj", &["git", "init", "--colocate"]);
    let rewrite = format!("url.{}.insteadOf", origin.display());
    let url = "https://github.com/o/r.git";
    run(&mirror, "git", &["config", &rewrite, url]);
    let head = run(&mirror, "git", &["rev-parse", "main"]);
    (mirror, origin, head)
}

/// Runs the job that pushes the head and opens the pull request, or updates
/// number `number`. Returns its result and what the branch names afterwards.
async fn open(number: Option<i64>) -> (Value, bool) {
    let root = temp_root("open-pr");
    let (mirror, origin, head) = mirror(&root);
    let connection = Connection::remote("http://127.0.0.1:9", "token", root.clone());
    let executor = Executor::new(Client::new(&connection).unwrap(), root.clone());
    let spec = json!({
        "hub": "github",
        "remote_url": "git@github.com:o/r.git",
        "base_bookmark": "trunk",
        "pull_request": {
            "run_id": "run", "number": number, "app_token": "jwt", "head_revision": head,
            "branch": "hul-7", "title": "Widget", "body": "A blue one.",
        },
    });
    let result = executor.job_open_pr(&mirror, &spec).await.unwrap();
    let pushed = run(&origin, "git", &["rev-parse", "refs/heads/hul-7"]) == head;
    let _ = fs::remove_dir_all(root);
    (result, pushed)
}

#[tokio::test]
async fn a_first_head_is_pushed_and_its_pull_request_opened() {
    let mut test_env = TestEnv::new().await;
    let opened = json!({ "html_url": "https://github.com/o/r/pull/8", "number": 8 });
    let seen = github(&mut test_env, "/repos/o/r/pulls", (201, opened)).await;

    let (result, pushed) = open(None).await;

    assert!(pushed);
    assert_eq!(
        result,
        json!({
            "run_id": "run",
            "pr_url": "https://github.com/o/r/pull/8",
            "pr_number": 8,
            "pr_branch": "hul-7",
        })
    );
    assert_eq!(
        posted_to(&seen, "/repos/o/r/pulls"),
        [json!({ "title": "Widget", "head": "hul-7", "base": "trunk", "body": "A blue one." })]
    );
}

#[tokio::test]
async fn a_reworked_head_is_pushed_and_its_pull_request_updated() {
    let mut test_env = TestEnv::new().await;
    let seen = github(&mut test_env, "/repos/o/r/pulls/7", (200, json!({}))).await;

    let (result, pushed) = open(Some(7)).await;

    assert!(pushed);
    assert_eq!(
        result,
        json!({
            "run_id": "run",
            "pr_url": "https://github.com/o/r/pull/7",
            "pr_number": 7,
            "pr_branch": "hul-7",
        })
    );
    assert_eq!(
        posted_to(&seen, "/repos/o/r/pulls/7"),
        [json!({ "title": "Widget", "body": "A blue one." })]
    );
}
