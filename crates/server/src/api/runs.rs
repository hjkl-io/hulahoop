//! The endpoints a runner drives a run through: capacity, claim, spec, heartbeat, events, the live diff and completion.

use super::room::{heartbeat_room, ClaimAnswer, RoomGrant};
use super::spec::{build_run_spec, build_spec};
use super::{authorize, fail, missing_key, refused_report, ApiResult, ApiState};
use crate::capacity::rooms::Claimed;
use crate::capacity::{Capacity, Need};
use crate::engine::{RunCompletion, TurnResult};
use crate::model::Run;
use crate::services::{MemoryService, RunService};
use axum::extract::rejection::JsonRejection;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Deserialize)]
pub(super) struct ClaimRequest {
    #[serde(default)]
    runner_id: Option<String>,
    /// The room the runner has for another run. A runner that sends none
    /// takes the oldest queued run, as before runs shared the host.
    #[serde(default)]
    capacity: Option<Capacity>,
    /// The runner starts runs light and asks for build room on their behalf;
    /// a runner that does not say is served as before.
    #[serde(default)]
    rooms: bool,
}

#[derive(Serialize)]
pub(super) struct RunEnvelope {
    run: Run,
    spec: Value,
    /// What the run is expected to take, so the runner keeps that much room
    /// for it while it runs.
    need: Need,
}

#[derive(Deserialize)]
pub(super) struct CapacityReport {
    capacity: Capacity,
}

/// The room a runner has while it takes nothing: every slot is taken, so it
/// does not claim, but the Tasks page and the waiting runs still hear from it.
pub(super) async fn report_capacity(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<CapacityReport>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    state
        .engine
        .report_capacity(&body.capacity)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn claim_run(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<ClaimRequest>,
) -> ApiResult<Option<ClaimAnswer>> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let Some(_claiming) = state.engine.claiming().await else {
        return Ok(Json(None));
    };
    let runner_id = body
        .runner_id
        .unwrap_or_else(|| state.runner_id_default.clone());
    let claimed = state
        .engine
        .claim(&runner_id, body.capacity, body.rooms)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let (run, need) = match claimed {
        None => return Ok(Json(None)),
        Some(Claimed::Room { run_id, need }) => {
            let room = RoomGrant { run_id, need };
            return Ok(Json(Some(ClaimAnswer::Room { room })));
        }
        Some(Claimed::Run(run, need)) => (run, need),
    };
    let (spec, memory) = match build_spec(&state.engine, &run).await {
        Ok(built) => built,
        Err(error) => {
            let Some(reason) = missing_key::refusal(&error) else {
                return Err(fail(StatusCode::INTERNAL_SERVER_ERROR, error));
            };
            state
                .engine
                .fail_before_start(run.id, &reason)
                .await
                .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
            return Ok(Json(None));
        }
    };
    // Only a claim counts as using the notes; a spec re-read must not.
    MemoryService::new(&state.engine.db)
        .record_use(&memory)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let envelope = RunEnvelope { run, spec, need };
    Ok(Json(Some(ClaimAnswer::Run(Box::new(envelope)))))
}

pub(super) async fn get_spec(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let run = RunService::new(&state.engine.db)
        .get(id)
        .await
        .map_err(|e| fail(StatusCode::NOT_FOUND, e))?;
    if !run.status_enum().is_live() {
        return Err(fail(StatusCode::CONFLICT, "run has already finished"));
    }
    let spec = build_run_spec(&state.engine, &run)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(spec))
}

#[derive(Deserialize)]
pub(super) struct HeartbeatRequest {
    pid: Option<i64>,
    pgid: Option<i64>,
}

pub(super) async fn heartbeat(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<HeartbeatRequest>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    // The run's status goes back, so a runner stops a run the server has
    // cancelled or declared dead instead of working on in its checkout.
    let status = state
        .engine
        .heartbeat(id, body.pid, body.pgid)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let mut reply = json!({ "ok": true, "status": status });
    if let Some(room) = heartbeat_room(&state.engine, id)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?
    {
        reply["room"] = room;
    }
    Ok(Json(reply))
}

/// What the run recorded through MCP's turn-result tools, read by the runner
/// when it names the turn's commit. All null when it recorded nothing.
pub(super) async fn turn_result(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
) -> ApiResult<TurnResult> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let result = RunService::new(&state.engine.db)
        .turn_result(id)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(result.unwrap_or_default()))
}

#[derive(Deserialize)]
pub(super) struct LiveDiffRequest {
    patch: String,
}

/// The working diff of a run in progress, reported by the runner whenever it
/// changed. Kept beside the run's artifacts and passed on to watchers.
pub(super) async fn live_diff(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<LiveDiffRequest>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    state
        .engine
        .record_live_diff(id, &body.patch)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub(super) struct EventRequest {
    kind: String,
    payload: Value,
}

pub(super) async fn append_event(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<EventRequest>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    state
        .engine
        .append_event(id, &body.kind, body.payload)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}

pub(super) async fn complete_run(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    body: Result<Json<RunCompletion>, JsonRejection>,
) -> Response {
    if let Err(status) = authorize(&state, &headers) {
        return fail(status, "bad token").into_response();
    }
    match body {
        Ok(Json(body)) => finish_run(&state, id, body).await.into_response(),
        Err(rejection) => refused_report::refuse(&state.engine, id, rejection).await,
    }
}

/// Ends the run with the report its runner sent.
async fn finish_run(state: &ApiState, id: Uuid, body: RunCompletion) -> ApiResult<Value> {
    let run = match state.engine.complete_run(id, body).await {
        Ok(run) => run,
        Err(error) => {
            // The agent did its part; the server did not. Record what happened,
            // give the turn back so the next attempt is not charged for it, and
            // answer 200 so the runner stops retrying a request that cannot work.
            if let Ok(failed) = RunService::new(&state.engine.db).get(id).await {
                let _ = state
                    .engine
                    .finish_server_error(failed.issue_id, failed.agent_id, &error.to_string(), id)
                    .await;
            }
            return Ok(Json(serde_json::json!({ "run": serde_json::Value::Null })));
        }
    };
    Ok(Json(
        json!({ "run": { "id": run.id.to_string(), "status": run.status } }),
    ))
}
