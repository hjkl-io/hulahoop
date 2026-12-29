//! The HTTP routes of sign-in, sign-up, setup and invites, and the setup page.

use super::members::sign_out;
use super::sessions::{create_invite, login, signup};
use super::setup::{complete_setup, setup_token_is_live};
use super::{bearer, device, profile, AuthError, Authenticator};
use crate::api::ApiState;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use std::sync::Arc;

/// The public sign-in routes, and the owner-only invite route.
pub fn router(state: Arc<ApiState>) -> Router {
    Router::new()
        .route("/setup", get(setup_page))
        .route("/auth/setup", post(setup))
        .route("/auth/login", post(login_route))
        .route("/auth/signup", post(signup_route))
        .route("/auth/logout", post(logout_route))
        .route("/auth/device", put(device::register_route))
        .route("/auth/invites", post(invite_route))
        .with_state(state)
}

#[derive(Deserialize)]
struct SetupQuery {
    token: String,
}

#[derive(Deserialize)]
struct SetupBody {
    token: String,
    name: String,
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct LoginBody {
    email: String,
    password: String,
}

#[derive(Deserialize)]
struct SignupBody {
    name: String,
    email: String,
    password: String,
    invite: Option<String>,
}

#[derive(Deserialize)]
struct InviteBody {
    role: Option<String>,
}

fn session_response(token: String) -> Response {
    Json(json!({ "token": token })).into_response()
}

async fn setup_page(
    State(state): State<Arc<ApiState>>,
    Query(query): Query<SetupQuery>,
) -> Result<Response, AuthError> {
    if !setup_token_is_live(&state.engine.db, &query.token).await? {
        return Err(AuthError::Forbidden(
            "the setup link is invalid, used or expired".into(),
        ));
    }
    // The link is a capability: keep it out of caches and `Referer` headers.
    Ok((
        [
            (header::CACHE_CONTROL, "no-store"),
            (header::REFERRER_POLICY, "no-referrer"),
        ],
        Html(SETUP_PAGE.replace("__TOKEN__", &html_escape(&query.token))),
    )
        .into_response())
}

async fn setup(
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SetupBody>,
) -> Result<Response, AuthError> {
    let person = profile(&body.name, &body.email, &body.password)?;
    let (_, session) = complete_setup(&state.engine.db, &body.token, person).await?;
    Ok(session_response(session))
}

async fn login_route(
    State(state): State<Arc<ApiState>>,
    Json(body): Json<LoginBody>,
) -> Result<Response, AuthError> {
    Ok(session_response(
        login(&state.engine.db, &body.email, &body.password).await?,
    ))
}

async fn signup_route(
    State(state): State<Arc<ApiState>>,
    Json(body): Json<SignupBody>,
) -> Result<Response, AuthError> {
    let person = profile(&body.name, &body.email, &body.password)?;
    Ok(session_response(
        signup(&state.engine.db, person, body.invite.as_deref()).await?,
    ))
}

async fn logout_route(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
) -> Result<StatusCode, AuthError> {
    sign_out(&state.engine.db, bearer(&headers)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn invite_route(
    State(state): State<Arc<ApiState>>,
    headers: HeaderMap,
    Json(body): Json<InviteBody>,
) -> Result<Response, AuthError> {
    let authenticator = Authenticator::new(state.engine.clone(), state.token.clone());
    let user = authenticator
        .resolve(bearer(&headers))
        .await?
        .ok_or(AuthError::Unauthorized)?;
    let role = body.role.as_deref().unwrap_or("member");
    let token = create_invite(&state.engine.db, user.id, role).await?;
    Ok(session_response(token))
}

fn html_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

const SETUP_PAGE: &str = r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><title>Set up Hulahoop</title></head>
<body>
<h1>Set up Hulahoop</h1>
<p>Create the owner of this server.</p>
<form id="setup">
  <input type="hidden" name="token" value="__TOKEN__">
  <p><label>Name <input name="name" required></label></p>
  <p><label>Email <input name="email" type="email" required></label></p>
  <p><label>Password <input name="password" type="password" minlength="8" required></label></p>
  <button type="submit">Create owner</button>
</form>
<p id="result"></p>
<script>
document.getElementById("setup").addEventListener("submit", async (event) => {
  event.preventDefault();
  const body = Object.fromEntries(new FormData(event.target));
  const response = await fetch("/auth/setup", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  document.getElementById("result").textContent = response.ok
    ? "Done. Sign in from the Hulahoop app."
    : "Could not set up: " + ((await response.json()).error || response.status);
});
</script>
</body></html>
"#;
