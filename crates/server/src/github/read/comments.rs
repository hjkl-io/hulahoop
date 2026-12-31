//! GitHub's line comments and review threads read into the hub's shapes.

use super::{non_empty, optional, text};
use crate::hub::HubLineComment;
use hulahoop_core::runspec::ReviewCommentInput;
use serde_json::Value;

/// A line comment as GitHub's REST API sent it. Never fails.
pub(in crate::github) fn line_comment_of(comment: &Value) -> HubLineComment {
    HubLineComment {
        id: format!("github-{}", comment["id"].as_i64().unwrap_or_default()),
        path: text(&comment["path"]),
        line: comment["line"].as_i64(),
        side: comment["side"].as_str().unwrap_or("RIGHT").to_string(),
        body: text(&comment["body"]),
        author: text(&comment["user"]["login"]),
        created_at: optional(&comment["created_at"]),
    }
}

/// Every comment of every unresolved thread. An outdated thread is still open,
/// so its comments stay, at the line they were made on.
pub(in crate::github) fn thread_comments(threads: &[Value]) -> Vec<ReviewCommentInput> {
    threads
        .iter()
        .filter(|thread| thread["isResolved"].as_bool() == Some(false))
        .flat_map(|thread| thread["comments"]["nodes"].as_array().into_iter().flatten())
        .filter_map(|comment| {
            let line = comment["line"]
                .as_i64()
                .or_else(|| comment["originalLine"].as_i64())?;
            Some(ReviewCommentInput {
                path: comment["path"].as_str().unwrap_or_default().to_string(),
                line,
                author: comment["author"]["login"]
                    .as_str()
                    .unwrap_or("ghost")
                    .to_string(),
                body: comment["body"].as_str().unwrap_or_default().to_string(),
                url: non_empty(&comment["url"]),
            })
        })
        .collect()
}

/// REST line comments whose line is still in the diff.
pub(in crate::github) fn rest_comments(comments: &[Value]) -> Vec<ReviewCommentInput> {
    comments
        .iter()
        .filter_map(|comment| {
            Some(ReviewCommentInput {
                path: comment["path"].as_str().unwrap_or_default().to_string(),
                line: comment["line"].as_i64()?,
                author: comment["user"]["login"]
                    .as_str()
                    .unwrap_or("ghost")
                    .to_string(),
                body: comment["body"].as_str().unwrap_or_default().to_string(),
                url: non_empty(&comment["html_url"]),
            })
        })
        .collect()
}
