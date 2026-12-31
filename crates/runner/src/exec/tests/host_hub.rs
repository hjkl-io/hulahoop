//! The hub a spec names: an unknown one is refused before the runner does
//! anything, and a spec that names none works as GitHub.

use super::concurrent_runs::{fake_server_with_status, temp_root, Seen};
use super::{agent_env, host_repository, job_review_pr, job_watch_checks, Executor, TestEnv};
use crate::client::{Client, Connection};
use crate::environment;
use crate::exec::hub::host_hub;
use hulahoop_core::GITHUB_API_ENV;
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

const REFUSAL: &str = "this runner does not know the hub `gitlab`";

/// A GitHub that covers `o/r`, with one green check on `abc` and no reviews
/// on pull request 7, and accepts whatever is posted to it.
async fn github(test_env: &mut TestEnv) -> Seen {
    let (base, seen) = fake_server_with_status(|path, _| {
        let answer = match path {
            "/repos/o/r/installation" => json!({ "id": 1 }),
            "/app/installations/1/access_tokens" => json!({ "token": "t" }),
            path if path.contains("/check-runs") => json!({
                "check_runs": [{ "name": "ci", "status": "completed", "conclusion": "success" }],
            }),
            path if path.contains("/reviews?") => json!([]),
            _ => json!({ "id": 5, "state": "APPROVED" }),
        };
        (200, answer)
    })
    .await;
    test_env.set(GITHUB_API_ENV, base);
    seen
}

/// A spec every pull request job accepts, with `hub` as its hub.
fn pull_spec(hub: &Value) -> Value {
    json!({
        "hub": hub,
        "remote_url": "https://github.com/o/r.git",
        "base_bookmark": "main",
        "pull_request": {
            "run_id": "run",
            "number": 7,
            "sha": "abc",
            "head_revision": "abc",
            "branch": "b",
            "verdict": "approved",
            "app_token": "jwt",
        },
    })
}

fn executor(root: &Path) -> Executor {
    let connection = Connection::remote("http://127.0.0.1:9", "token", root.to_path_buf());
    Executor::new(Client::new(&connection).unwrap(), root.to_path_buf())
}

#[tokio::test]
async fn an_unknown_hub_is_refused_before_any_request() {
    let mut test_env = TestEnv::new().await;
    let seen = github(&mut test_env).await;
    let root = temp_root("unknown-hub");
    let spec = pull_spec(&json!("gitlab"));

    let watched = job_watch_checks(&spec).await;
    let reviewed = job_review_pr(&spec).await;
    let opened = executor(&root).job_open_pr(&root, &spec).await;

    for (job, result) in [("watch", watched), ("review", reviewed), ("open", opened)] {
        let error = result.expect_err(job);
        assert_eq!(error.to_string(), REFUSAL, "{job}");
    }
    let requests = seen.lock().unwrap().clone();
    assert!(requests.is_empty(), "requests were made: {requests:?}");
    let _ = fs::remove_dir_all(root);
}

/// The refusal comes before the clone, with a token to send and without one.
#[tokio::test]
async fn an_unknown_hub_is_refused_before_the_mirror_is_cloned() {
    for token in [json!("t"), Value::Null] {
        let root = temp_root("unknown-hub-mirror");
        let mirror = root.join("mirrors").join("one");
        let spec = json!({
            "hub": "gitlab",
            "repo_path": mirror,
            "clone_url": root.join("no-such-origin"),
            "clone_token": token,
        });

        let error = host_repository(&spec).await.unwrap_err();

        assert_eq!(error.to_string(), REFUSAL, "token {token}");
        assert!(!mirror.exists());
        assert!(!root.join("mirrors").exists(), "the clone was started");
        let _ = fs::remove_dir_all(root);
    }
}

/// An agent is not handed a token under GitHub's names for another hub.
#[test]
fn an_unknown_hub_gives_the_agent_no_environment() {
    let root = temp_root("unknown-hub-env");
    let home = root.join("home");
    fs::create_dir_all(&home).unwrap();
    let spec = json!({ "hub": "gitlab", "agent_name": "dev", "github_token": "t" });

    let result = agent_env(&spec, &root, &root, &home, None, environment::host());

    assert_eq!(result.unwrap_err().to_string(), REFUSAL);
    let _ = fs::remove_dir_all(root);
}

/// A spec written before the key existed, and one of a run without a
/// repository, still work.
#[tokio::test]
async fn a_job_that_names_no_hub_works_as_github() {
    let mut test_env = TestEnv::new().await;
    github(&mut test_env).await;
    let mut absent = pull_spec(&Value::Null);
    absent.as_object_mut().unwrap().remove("hub");

    for spec in [absent, pull_spec(&Value::Null), pull_spec(&json!("github"))] {
        let result = job_watch_checks(&spec).await.unwrap();
        assert_eq!(result["conclusion"], "success", "{spec}");
    }
}

#[test]
fn no_hub_and_github_are_the_same_hub() {
    for spec in [
        json!({}),
        json!({ "hub": null }),
        json!({ "hub": "github" }),
    ] {
        let hub = host_hub(&spec).unwrap();
        assert_eq!(
            hub.pull_url("o", "r", 7),
            "https://github.com/o/r/pull/7",
            "{spec}"
        );
    }
}

/// A hub that is not a name is refused, not taken for an absent one.
#[test]
fn a_hub_that_is_not_a_name_is_refused() {
    for (hub, named) in [(json!(""), ""), (json!(7), "7"), (json!(false), "false")] {
        let error = host_hub(&json!({ "hub": hub })).err().expect(named);
        assert_eq!(
            error.to_string(),
            format!("this runner does not know the hub `{named}`")
        );
    }
}
