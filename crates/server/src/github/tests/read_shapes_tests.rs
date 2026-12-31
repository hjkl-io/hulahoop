//! GitHub's checks, files, comments, repository and account JSON read into the
//! hub's shapes. The defaults are the ones `pulls/` applied when it read the
//! JSON itself.

use super::read::{
    account_of, checks_of, file_of, line_comment_of, note_of, repo_info_of, rest_comments,
    thread_comments,
};
use crate::hub::{
    HubAccount, HubCheck, HubChecks, HubCi, HubFile, HubLineComment, HubRepoInfo, MergeHow,
};
use hulahoop_core::runspec::{CheckAnnotation, ReviewCommentInput};
use serde_json::{json, Value};

#[test]
fn check_runs_come_first_and_statuses_are_read_as_checks() {
    let runs = [json!({
        "id": 15,
        "name": "CodeQL",
        "status": "completed",
        "conclusion": "failure",
        "html_url": "https://github.com/acme/widgets/runs/15",
        "output": {"title": "3 alerts", "summary": "Look here", "annotations_count": 3}
    })];
    let combined = json!({"state": "failure", "statuses": [
        {"context": "deploy", "state": "failure", "description": "deploy broke",
         "target_url": "https://ci/deploy"},
        {"context": "preview", "state": "pending", "description": " ", "target_url": null}
    ]});
    assert_eq!(
        checks_of(&runs, &combined),
        HubChecks {
            state: HubCi::Failing,
            checks: vec![
                HubCheck {
                    id: Some(15),
                    name: "CodeQL".into(),
                    status: "completed".into(),
                    conclusion: Some("failure".into()),
                    url: Some("https://github.com/acme/widgets/runs/15".into()),
                    title: Some("3 alerts".into()),
                    summary: Some("Look here".into()),
                    notes: 3,
                },
                HubCheck {
                    id: None,
                    name: "deploy".into(),
                    status: "completed".into(),
                    conclusion: Some("failure".into()),
                    url: Some("https://ci/deploy".into()),
                    title: None,
                    summary: Some("deploy broke".into()),
                    notes: 0,
                },
                HubCheck {
                    id: None,
                    name: "preview".into(),
                    status: "in_progress".into(),
                    conclusion: None,
                    url: None,
                    title: None,
                    summary: None,
                    notes: 0,
                },
            ],
        }
    );
}

#[test]
fn a_check_run_with_nothing_in_it_reads_as_defaults() {
    assert_eq!(
        checks_of(&[json!({})], &Value::Null).checks,
        [HubCheck {
            id: None,
            name: String::new(),
            status: String::new(),
            conclusion: None,
            url: None,
            title: None,
            summary: None,
            notes: 0,
        }]
    );
}

#[test]
fn the_state_covers_runs_and_statuses_together() {
    let passed = [json!({"status": "completed", "conclusion": "success"})];
    let going = [json!({"status": "in_progress", "conclusion": null})];
    let combined = |state: &str| json!({"state": state, "statuses": [{"state": state}]});
    assert_eq!(checks_of(&passed, &Value::Null).state, HubCi::Passing);
    assert_eq!(checks_of(&going, &Value::Null).state, HubCi::Running);
    assert_eq!(
        checks_of(&passed, &combined("pending")).state,
        HubCi::Running
    );
    assert_eq!(checks_of(&going, &combined("error")).state, HubCi::Failing);
}

#[test]
fn a_commit_nothing_reported_on_has_no_checks() {
    // GitHub answers `pending` for a commit without a single status.
    let combined = json!({"state": "pending", "statuses": []});
    assert_eq!(
        checks_of(&[], &combined),
        HubChecks {
            state: HubCi::None,
            checks: Vec::new(),
        }
    );
}

#[test]
fn an_annotation_reads_every_field_and_defaults_what_is_missing() {
    let whole = json!({
        "path": "src/db.rs", "start_line": 12, "annotation_level": "failure",
        "title": "rust/sql-injection", "message": "User input reaches a query"
    });
    assert_eq!(
        note_of(&whole),
        CheckAnnotation {
            path: "src/db.rs".into(),
            start_line: 12,
            level: "failure".into(),
            title: Some("rust/sql-injection".into()),
            message: "User input reaches a query".into(),
        }
    );
    assert_eq!(
        note_of(&json!({})),
        CheckAnnotation {
            path: String::new(),
            start_line: 0,
            level: String::new(),
            title: None,
            message: String::new(),
        }
    );
}

#[test]
fn a_renamed_file_keeps_its_old_path_and_a_binary_one_has_no_patch() {
    let renamed = json!({
        "filename": "src/new.rs", "previous_filename": "src/old.rs", "status": "renamed",
        "additions": 4, "deletions": 2, "patch": "@@ -1 +1 @@"
    });
    assert_eq!(
        file_of(&renamed),
        HubFile {
            path: "src/new.rs".into(),
            previous_path: Some("src/old.rs".into()),
            status: "renamed".into(),
            additions: 4,
            deletions: 2,
            patch: Some("@@ -1 +1 @@".into()),
        }
    );
    assert_eq!(
        file_of(&json!({"filename": "logo.png", "status": "added"})),
        HubFile {
            path: "logo.png".into(),
            previous_path: None,
            status: "added".into(),
            additions: 0,
            deletions: 0,
            patch: None,
        }
    );
}

#[test]
fn a_line_comment_reads_every_field_and_defaults_what_is_missing() {
    let whole = json!({
        "id": 7, "path": "src/lib.rs", "line": 2, "side": "LEFT", "body": "nice",
        "user": {"login": "octo"}, "created_at": "2026-01-01T00:00:00Z"
    });
    assert_eq!(
        line_comment_of(&whole),
        HubLineComment {
            id: "github-7".into(),
            path: "src/lib.rs".into(),
            line: Some(2),
            side: "LEFT".into(),
            body: "nice".into(),
            author: "octo".into(),
            created_at: Some("2026-01-01T00:00:00Z".into()),
        }
    );
    assert_eq!(
        line_comment_of(&json!({})),
        HubLineComment {
            id: "github-0".into(),
            path: String::new(),
            line: None,
            side: "RIGHT".into(),
            body: String::new(),
            author: String::new(),
            created_at: None,
        }
    );
}

#[test]
fn a_repository_that_says_nothing_of_itself_allows_every_merge_method() {
    assert_eq!(
        repo_info_of(&json!({})),
        HubRepoInfo {
            description: None,
            can_push: None,
            merge_methods: vec![MergeHow::Merge, MergeHow::Squash, MergeHow::Rebase],
        }
    );
}

#[test]
fn a_repository_reads_its_description_and_the_methods_it_allows() {
    let read = repo_info_of(&json!({
        "description": " Widgets ",
        "permissions": {"pull": true, "push": true},
        "allow_merge_commit": true,
        "allow_rebase_merge": false
    }));
    assert_eq!(
        read,
        HubRepoInfo {
            description: Some(" Widgets ".into()),
            can_push: Some(true),
            merge_methods: vec![MergeHow::Merge, MergeHow::Squash],
        }
    );
}

#[test]
fn a_token_can_push_only_when_the_permissions_say_so() {
    let can_push = |permissions: Value| repo_info_of(&json!({"permissions": permissions})).can_push;
    assert_eq!(can_push(json!({"push": false})), Some(false));
    assert_eq!(can_push(json!({"pull": true})), Some(false));
    assert_eq!(can_push(Value::Null), None);
}

#[test]
fn an_account_without_a_login_reads_as_an_empty_one() {
    let whole = json!({"login": "ada", "name": "Ada", "avatar_url": "https://avatars/ada"});
    assert_eq!(
        account_of(&whole),
        HubAccount {
            login: "ada".into(),
            name: Some("Ada".into()),
            avatar_url: Some("https://avatars/ada".into()),
        }
    );
    assert_eq!(
        account_of(&json!({"name": "  "})),
        HubAccount {
            login: String::new(),
            name: None,
            avatar_url: None,
        }
    );
}

#[test]
fn unresolved_threads_keep_their_comments_at_the_line_they_were_made_on() {
    let threads = [
        json!({"isResolved": true, "comments": {"nodes": [
            {"path": "a.rs", "line": 1, "body": "settled", "author": {"login": "octo"}}
        ]}}),
        json!({"isResolved": false, "isOutdated": true, "comments": {"nodes": [
            {"path": "b.rs", "line": null, "originalLine": 9, "body": "still open",
             "author": null, "url": "https://github.com/c/1"},
            {"path": "b.rs", "line": null, "originalLine": null, "body": "on no line",
             "author": {"login": "octo"}}
        ]}}),
    ];
    assert_eq!(
        thread_comments(&threads),
        [ReviewCommentInput {
            path: "b.rs".into(),
            line: 9,
            author: "ghost".into(),
            body: "still open".into(),
            url: Some("https://github.com/c/1".into()),
        }]
    );
}

#[test]
fn rest_comments_without_a_line_are_left_out() {
    let comments = [
        json!({"path": "a.rs", "line": 3, "body": "keep", "user": null,
               "html_url": "https://github.com/c/2"}),
        json!({"path": "b.rs", "line": null, "body": "outdated", "user": {"login": "octo"}}),
    ];
    assert_eq!(
        rest_comments(&comments),
        [ReviewCommentInput {
            path: "a.rs".into(),
            line: 3,
            author: "ghost".into(),
            body: "keep".into(),
            url: Some("https://github.com/c/2".into()),
        }]
    );
}
