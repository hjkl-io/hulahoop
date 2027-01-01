//! GitHub's JSON read into the hub's shapes: pull requests, reviews, files,
//! repositories and accounts here; checks, comments and issues in their own modules.
//! This is the one place those JSON paths are read; the defaults are the ones the
//! pull request code applied when it read the JSON itself.

use crate::hub::{
    ConflictCheck, HubAccount, HubFile, HubPull, HubRepoInfo, HubReview, HubUser, MergeHow,
};
use serde_json::Value;

mod checks;
mod comments;
mod issues;

pub(crate) use checks::ci_state;
pub(super) use checks::{checks_of, note_of};
pub(super) use comments::{line_comment_of, rest_comments, thread_comments};
pub(super) use issues::{issue_comment_of, issue_of, milestone_of};

/// A pull request as GitHub sent it, in a listing or read alone. Never fails:
/// a missing field reads as its default, a missing number as 0.
pub(crate) fn pull_of(pull: &Value) -> HubPull {
    HubPull {
        number: pull["number"].as_i64().unwrap_or_default(),
        title: text(&pull["title"]),
        url: text(&pull["html_url"]),
        body: non_empty(&pull["body"]),
        state: text(&pull["state"]),
        draft: pull["draft"].as_bool().unwrap_or_default(),
        merged: pull["merged"].as_bool() == Some(true) || !pull["merged_at"].is_null(),
        merged_at: optional(&pull["merged_at"]),
        closed_at: optional(&pull["closed_at"]),
        created_at: optional(&pull["created_at"]),
        updated_at: optional(&pull["updated_at"]),
        merge_commit_sha: optional(&pull["merge_commit_sha"]),
        author: user_of(&pull["user"]),
        head_ref: text(&pull["head"]["ref"]),
        head_sha: text(&pull["head"]["sha"]),
        head_repo: optional(&pull["head"]["repo"]["full_name"]),
        base_ref: text(&pull["base"]["ref"]),
        additions: pull["additions"].as_i64(),
        deletions: pull["deletions"].as_i64(),
        changed_files: pull["changed_files"].as_i64(),
        conflicts: conflicts_of(pull),
        requested_reviewers: logins(&pull["requested_reviewers"]),
    }
}

/// A review as GitHub sent it. Never fails.
pub(crate) fn review_of(review: &Value) -> HubReview {
    HubReview {
        author: text(&review["user"]["login"]),
        bot: is_bot(&review["user"]),
        state: text(&review["state"]),
        commit: optional(&review["commit_id"]),
        body: non_empty(&review["body"]),
        submitted_at: optional(&review["submitted_at"]),
    }
}

/// A changed file as GitHub sent it. Never fails.
pub(super) fn file_of(file: &Value) -> HubFile {
    HubFile {
        path: text(&file["filename"]),
        previous_path: non_empty(&file["previous_filename"]),
        status: text(&file["status"]),
        additions: file["additions"].as_i64().unwrap_or_default(),
        deletions: file["deletions"].as_i64().unwrap_or_default(),
        patch: optional(&file["patch"]),
    }
}

/// A repository as the asking token sees it. Never fails.
pub(super) fn repo_info_of(repo: &Value) -> HubRepoInfo {
    let permissions = &repo["permissions"];
    HubRepoInfo {
        description: optional(&repo["description"]),
        can_push: permissions
            .is_object()
            .then(|| permissions["push"].as_bool() == Some(true)),
        merge_methods: merge_methods(repo),
    }
}

/// The account a token belongs to. Never fails.
pub(super) fn account_of(user: &Value) -> HubAccount {
    HubAccount {
        login: text(&user["login"]),
        name: non_empty(&user["name"]),
        avatar_url: non_empty(&user["avatar_url"]),
    }
}

/// Whether GitHub's answer names the number of a pull request, an issue or a
/// milestone.
pub(super) fn has_number(entry: &Value) -> bool {
    entry["number"].as_i64().is_some()
}

/// The merge methods the repository accepts, from its settings.
fn merge_methods(repo: &Value) -> Vec<MergeHow> {
    [
        ("allow_merge_commit", MergeHow::Merge),
        ("allow_squash_merge", MergeHow::Squash),
        ("allow_rebase_merge", MergeHow::Rebase),
    ]
    .into_iter()
    // A token that cannot administer the repository may not be told; GitHub's
    // default then is that every method is allowed.
    .filter(|(key, _)| repo[key].as_bool().unwrap_or(true))
    .map(|(_, method)| method)
    .collect()
}

fn user_of(user: &Value) -> HubUser {
    HubUser {
        login: text(&user["login"]),
        avatar_url: non_empty(&user["avatar_url"]),
        bot: is_bot(user),
    }
}

fn is_bot(user: &Value) -> bool {
    user["type"].as_str() == Some("Bot")
}

/// A listing leaves `mergeable` out; a read alone sends `null` while GitHub
/// is still computing it.
fn conflicts_of(pull: &Value) -> ConflictCheck {
    match pull.get("mergeable") {
        None => ConflictCheck::NotAsked,
        Some(Value::Bool(true)) => ConflictCheck::Clean,
        Some(Value::Bool(false)) => ConflictCheck::Conflicting,
        Some(_) => ConflictCheck::Pending,
    }
}

fn logins(users: &Value) -> Vec<String> {
    users
        .as_array()
        .map(|users| {
            users
                .iter()
                .filter_map(|user| user["login"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

fn text(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_string()
}

fn optional(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

/// The text, when it holds more than blanks.
fn non_empty(value: &Value) -> Option<String> {
    value
        .as_str()
        .filter(|text| !text.trim().is_empty())
        .map(str::to_string)
}
