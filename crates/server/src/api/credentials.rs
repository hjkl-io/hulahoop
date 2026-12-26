//! A login the harness refreshed during a run or a Lumi job, handed back by the runner.

use super::{authorize, fail, ApiResult, ApiState};
use crate::connectors::Credential;
use crate::engine::Engine;
use crate::services::runner_jobs::IssuedLogin;
use crate::services::{RunService, RunnerJobService};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

/// An OAuth login the harness refreshed during a run, handed back by the
/// runner. The entry is a secret: it is sealed and never logged.
#[derive(Deserialize)]
pub(super) struct RefreshedCredential {
    connector: String,
    row: Uuid,
    entry: Value,
}

/// A run hands back only while it runs, and only the login it was issued at
/// claim (`runs.credential_refresh`): the connector and the row both match.
pub(super) async fn refreshed_run_credential(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<RefreshedCredential>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let issued = RunService::new(&state.engine.db)
        .issued_login(id)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some((status, issued)) = issued else {
        return Err(fail(StatusCode::NOT_FOUND, "no run with that id"));
    };
    store_refreshed(&state.engine, &body, status == "running", issued).await
}

/// A Lumi job hands back on the same terms as a run.
pub(super) async fn refreshed_job_credential(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<RefreshedCredential>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let issued = RunnerJobService::new(&state.engine.db)
        .issued_login(id)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some(IssuedLogin {
        status,
        credential_refresh: issued,
        ..
    }) = issued.filter(|job| job.kind == "lumi")
    else {
        return Err(fail(StatusCode::NOT_FOUND, "no Lumi job with that id"));
    };
    store_refreshed(&state.engine, &body, status == "running", issued).await
}

/// Store a handed-back login when its owner is still running and it is the
/// login the owner was issued; otherwise answer `{stored: false}`.
async fn store_refreshed(
    engine: &Engine,
    body: &RefreshedCredential,
    running: bool,
    issued: Option<String>,
) -> ApiResult<Value> {
    let issued = issued.and_then(|issued| serde_json::from_str::<Value>(&issued).ok());
    let matches = issued.is_some_and(|issued| {
        issued["connector"].as_str() == Some(body.connector.as_str())
            && issued["row"].as_str() == Some(body.row.to_string().as_str())
    });
    if !running || !matches {
        return Ok(Json(json!({ "stored": false })));
    }
    let stored = engine
        .store_refreshed_oauth(&body.connector, body.row, &body.entry)
        .await
        .map_err(|e| fail(StatusCode::BAD_REQUEST, e))?;
    Ok(Json(json!({ "stored": stored })))
}

/// What a hand-back must match: the connector and row of the login a run or a
/// Lumi job was given, or null when it was given nothing to refresh.
pub(super) fn issued_refresh(credential: &Credential) -> Option<String> {
    credential
        .refresh
        .as_ref()
        .map(|refresh| json!({ "connector": refresh.connector, "row": refresh.row }).to_string())
}
