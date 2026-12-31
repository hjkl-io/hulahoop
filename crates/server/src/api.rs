//! Internal HTTP API. This is the only door between the runner and the
//! database, which is what keeps the server the single SQLite writer.

use crate::engine::Engine;
use crate::model::Repo;
use artifacts::artifact_bytes;
use axum::extract::DefaultBodyLimit;
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, StatusCode};
use axum::routing;
use axum::routing::post;
use axum::{Json, Router};
use credentials::{refreshed_job_credential, refreshed_run_credential};
use hulahoop_core::contract;
#[cfg(test)]
pub(crate) use job_spec::build_job_spec;
use jobs::{claim_job, complete_job};
use locks::{lock_repo, unlock_repo};
use runs::{
    append_event, claim_run, complete_run, get_spec, heartbeat, live_diff, report_capacity,
    turn_result,
};
use serde_json::{json, Value};
#[cfg(test)]
pub(crate) use spec_parts::run_comments;
pub(crate) use spec_parts::run_plan;
use std::fmt::Display;
use std::path;
use std::path::PathBuf;
use std::sync::Arc;

mod artifacts;
pub(crate) mod blocked_answer;
mod credentials;
mod job_spec;
mod jobs;
mod locks;
mod login_sync;
mod missing_key;
mod part_of;
mod refused_report;
mod repository;
pub(crate) mod returned;
pub(crate) mod room;
mod runs;
mod spec;
mod spec_parts;
mod started_by;
mod sub_tasks_input;
mod update;

pub struct ApiState {
    pub engine: Arc<Engine>,
    pub token: String,
    pub runner_id_default: String,
}

/// The url a repository is cloned from. Every repository works from a clone
/// Hulahoop owns, so one without a url cannot run; the runner says so when it
/// is handed `null` here.
pub(crate) fn clone_url(repo: &Repo) -> Option<String> {
    repo.remote_url
        .as_deref()
        .map(str::trim)
        .filter(|url| !url.is_empty())
        .map(str::to_string)
}

/// Where a run finds the repository it works from: the mirror under the data
/// directory, cloned from the repository's url and fetched by the runner. A
/// checkout the user works in is never touched. The mirror also keeps a private
/// clone possible: the server mints a token scoped to that one repository and
/// hands it to the runner.
fn host_path(repo: &Repo, data_dir: &path::Path) -> PathBuf {
    contract::mirror_dir(data_dir, &repo.id)
}

/// A task title as a commit subject: its first line, at most 72 characters.
fn commit_title(title: &str) -> String {
    title
        .lines()
        .next()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(72)
        .collect()
}

pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/internal/runs/claim", post(claim_run))
        .route("/internal/runner/capacity", post(report_capacity))
        .route("/internal/runs/{id}/spec", routing::get(get_spec))
        .route("/internal/runs/{id}/heartbeat", post(heartbeat))
        .route("/internal/runs/{id}/turn-result", routing::get(turn_result))
        .route("/internal/runs/{id}/events", post(append_event))
        // A live diff is capped by the runner at a byte limit; the body limit is
        // said here so the two cannot drift apart into a silent 413.
        .route(
            "/internal/runs/{id}/diff",
            post(live_diff).layer(DefaultBodyLimit::max(hulahoop_core::LIVE_DIFF_BODY_LIMIT)),
        )
        // A completion is trimmed by the runner to limits in core; the body
        // limit is said from the same place so the two cannot drift apart.
        .route(
            "/internal/runs/{id}/complete",
            post(complete_run).layer(DefaultBodyLimit::max(hulahoop_core::COMPLETION_BODY_LIMIT)),
        )
        .route(
            "/internal/runs/{id}/credential",
            post(refreshed_run_credential),
        )
        .route(
            "/internal/jobs/{id}/credential",
            post(refreshed_job_credential),
        )
        .route(
            "/internal/runs/{id}/credential/sync",
            post(login_sync::sync_run_login),
        )
        .route(
            "/internal/jobs/{id}/credential/sync",
            post(login_sync::sync_job_login),
        )
        .route("/internal/jobs/claim", post(claim_job))
        .route(
            "/internal/jobs/{id}/complete",
            // A first fetch reports the base's whole line of commits.
            post(complete_job).layer(DefaultBodyLimit::max(hulahoop_core::COMPLETION_BODY_LIMIT)),
        )
        .route("/internal/repos/{id}/lock", post(lock_repo))
        .route("/internal/repos/{id}/unlock", post(unlock_repo))
        // The desktop fetches artifact bytes with its bearer token, so a download is
        // an authenticated read rather than a public URL.
        .route("/artifacts/{id}", routing::get(artifact_bytes))
        .merge(update::routes())
        .with_state(state)
}

fn authorize(state: &ApiState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let provided = headers
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    // Constant-time compare: the token is the only thing between a run and the
    // ability to claim arbitrary work.
    if same_token(&state.token, provided) {
        Ok(())
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

/// Compares a presented token with the server's in constant time, so how long
/// a wrong guess takes says nothing about how close it was. Shared by the
/// runner API and the GraphQL WebSocket's `connection_init`.
pub(crate) fn same_token(expected: &str, provided: &str) -> bool {
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    let mut diff = u8::from(expected.len() != provided.len());
    for index in 0..expected.len().max(provided.len()) {
        let a = *expected.get(index).unwrap_or(&0);
        let b = *provided.get(index).unwrap_or(&0);
        diff |= a ^ b;
    }
    diff == 0
}

type ApiResult<T> = Result<Json<T>, (StatusCode, Json<Value>)>;

fn fail(status: StatusCode, message: impl Display) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": message.to_string() })))
}

#[cfg(test)]
mod tests;
