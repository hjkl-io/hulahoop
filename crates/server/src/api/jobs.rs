//! The endpoints a runner claims and completes a runner job through.

use super::job_spec::build_job_spec;
use super::{authorize, fail, missing_key, ApiResult, ApiState};
use crate::model::RunnerJob;
use crate::services::RunnerJobService;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Serialize)]
pub(super) struct JobEnvelope {
    job: RunnerJob,
    spec: Value,
}

#[derive(Deserialize)]
pub(super) struct ClaimJobRequest {
    #[serde(default)]
    lumi: bool,
}

pub(super) async fn claim_job(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(request): Json<ClaimJobRequest>,
) -> ApiResult<Option<JobEnvelope>> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    let Some(_claiming) = state.engine.claiming().await else {
        return Ok(Json(None));
    };
    let job = RunnerJobService::new(&state.engine.db)
        .claim(request.lumi)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    let Some(job) = job else {
        return Ok(Json(None));
    };
    let spec = match build_job_spec(&state.engine, &job).await {
        Ok(spec) => spec,
        Err(error) => {
            // Claiming already moved the job to running. Complete it so Lumi's
            // question gets an answer even when credential resolution fails.
            let reason = missing_key::refusal(&error).unwrap_or_else(|| {
                "Runner job setup failed; check the repository and model connector".into()
            });
            state
                .engine
                .complete_job(job.id, Value::Null, Some(reason))
                .await
                .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
            return Ok(Json(None));
        }
    };
    Ok(Json(Some(JobEnvelope { job, spec })))
}

#[derive(Deserialize)]
pub(super) struct JobCompleteRequest {
    #[serde(default)]
    result: Value,
    #[serde(default)]
    error: Option<String>,
}

pub(super) async fn complete_job(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Path(id): Path<Uuid>,
    Json(body): Json<JobCompleteRequest>,
) -> ApiResult<Value> {
    authorize(&state, &headers).map_err(|s| fail(s, "bad token"))?;
    state
        .engine
        .complete_job(id, body.result, body.error)
        .await
        .map_err(|e| fail(StatusCode::INTERNAL_SERVER_ERROR, e))?;
    Ok(Json(json!({ "ok": true })))
}
