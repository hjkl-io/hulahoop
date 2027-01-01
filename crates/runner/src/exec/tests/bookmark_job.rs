//! The bookmark job answers with a revision only when jj set the bookmark;
//! a refusal fails the job with what jj said.

use super::concurrent_runs::{fake_server_with_status, posted_to, sh, temp_root, Seen};
use super::{contract, Executor};
use crate::client::{Client, Connection};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use uuid::Uuid;

/// A git origin with one commit on `main`, and that commit's id.
fn origin(root: &Path) -> (PathBuf, String) {
    let origin = root.join("origin");
    fs::create_dir_all(&origin).unwrap();
    fs::write(origin.join("file.txt"), "text\n").unwrap();
    let git = |args: &[&str]| {
        let mut all = vec!["-c", "user.name=t", "-c", "user.email=t@t"];
        all.extend_from_slice(args);
        sh(&origin, "git", &all)
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["add", "-A"]);
    git(&["commit", "-qm", "first"]);
    let commit = git(&["rev-parse", "refs/heads/main"]);
    (origin, commit)
}

/// Runs one job that sets the bookmark `name` to the origin's `main`. Returns
/// what the job reported to the server, and the mirror it worked in.
async fn bookmark(root: &Path, origin: &Path, name: &str) -> (Value, PathBuf) {
    let data = root.join("data");
    fs::create_dir_all(&data).unwrap();
    let (base, seen): (String, Seen) = fake_server_with_status(|_, _| (200, json!({}))).await;
    let client = Client::new(&Connection::remote(&base, "token", data.clone())).unwrap();
    let executor = Executor::new(client, data.clone());
    let (job, repo) = (Uuid::now_v7(), Uuid::now_v7());
    let mirror = contract::mirror_dir(&data, &repo);
    let envelope = json!({
        "job": { "id": job },
        "spec": {
            "job_id": job,
            "kind": "bookmark",
            "repo_id": repo,
            "repo_path": mirror,
            "clone_url": origin,
            "clone_token": null,
            "data_dir": data,
            "payload": { "name": name, "from": "main@origin" },
        },
    });
    executor.run_job(envelope).await.unwrap();
    let mut posted = posted_to(&seen, &format!("/internal/jobs/{job}/complete"));
    assert_eq!(posted.len(), 1, "the job reports once: {posted:?}");
    (posted.remove(0), mirror)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bookmark_jj_refuses_fails_the_job_and_reports_no_revision() {
    let root = temp_root("bookmark-refused");
    let (origin, _) = origin(&root);

    // jj cannot parse a bookmark name with spaces in it.
    let (body, mirror) = bookmark(&root, &origin, "not a name").await;

    let listed = sh(
        &mirror,
        "jj",
        &["--ignore-working-copy", "bookmark", "list"],
    );
    assert!(!listed.contains("not a name"), "jj took the name: {listed}");
    assert!(body["result"].is_null(), "a revision was reported: {body}");
    let error = body["error"].as_str().expect("the job failed");
    assert!(error.contains("bookmark name"), "not jj's words: {error}");
    assert!(error.contains("not a name"), "{error}");
    let _ = fs::remove_dir_all(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bookmark_that_is_set_reports_its_revision() {
    let root = temp_root("bookmark-set");
    let (origin, commit) = origin(&root);

    let (body, mirror) = bookmark(&root, &origin, "candidate/one").await;

    assert!(body["error"].is_null(), "the job failed: {body}");
    assert_eq!(body["result"]["revision"], json!(commit), "{body}");
    let set = sh(
        &mirror,
        "jj",
        &[
            "--ignore-working-copy",
            "log",
            "-r",
            "candidate/one",
            "--no-graph",
            "-T",
            "commit_id",
        ],
    );
    assert_eq!(set, commit);
    let _ = fs::remove_dir_all(root);
}
