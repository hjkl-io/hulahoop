//! Who is calling. Every request resolves to a user: the server token is the
//! local owner (the machine credential, no login), a session token is the person
//! who signed in, and a personal API token is its owner. Runners keep the server
//! token and never reach this module's user routes.
//!
//! Library choice: no Rust crate covers what BetterAuth does, and the
//! session-cookie stack (`axum-login`, `tower-sessions`) assumes browser cookies,
//! while the desktop and a future MCP client present a bearer token. Sessions are
//! therefore random bearer tokens kept hashed in SQLite, and passwords are
//! Argon2id (PHC strings) through `password-auth` 1.0. `oauth2`/`openidconnect`
//! can slot in behind `resolve`.

use crate::api::same_token;
use crate::db::sha256_hex;
use crate::engine::Engine;
use crate::services::{ApiTokenService, SessionService};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::RngCore;
use serde_json::json;
use std::sync::Arc;
use uuid::Uuid;

mod device;
mod members;
mod passwords;
mod routes;
mod sessions;
mod setup;

pub use members::{
    create_api_token, purge_expired_sessions, remove_member, require_owner, revoke_api_token,
    set_member_role, sign_out,
};
pub use routes::router;
pub use sessions::{create_invite, primary_workspace, registration, set_registration};
pub use setup::{create_owner, issue_setup_token, needs_setup};

const MIN_PASSWORD_LENGTH: usize = 8;
// Caps keep an unauthenticated form from handing the KDF or the database an
// unbounded value.
const MAX_PASSWORD_LENGTH: usize = 1024;
const MAX_NAME_LENGTH: usize = 200;
const MAX_EMAIL_LENGTH: usize = 254;

pub const REGISTRATION_MODES: [&str; 3] = ["closed", "invite", "open"];
pub const ROLES: [&str; 2] = ["owner", "member"];

/// The user a request acts as, put into the GraphQL context and the request
/// extensions once its bearer has been checked.
#[derive(Debug, Clone, Copy)]
pub struct CurrentUser {
    pub id: Uuid,
}

/// Why an auth call failed, in the HTTP status a client can act on.
#[derive(Debug)]
pub enum AuthError {
    Invalid(String),
    Unauthorized,
    Forbidden(String),
    Internal(anyhow::Error),
}

impl<E: Into<anyhow::Error>> From<E> for AuthError {
    fn from(error: E) -> Self {
        Self::Internal(error.into())
    }
}

/// The message a person sees for `error`, outside HTTP.
pub fn describe(error: &AuthError) -> String {
    match error {
        AuthError::Invalid(message) | AuthError::Forbidden(message) => message.clone(),
        AuthError::Unauthorized => "unauthorized".into(),
        AuthError::Internal(error) => format!("{error:#}"),
    }
}

impl IntoResponse for AuthError {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Self::Invalid(message) => (StatusCode::BAD_REQUEST, message),
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized".to_string()),
            Self::Forbidden(message) => (StatusCode::FORBIDDEN, message),
            Self::Internal(error) => {
                tracing::error!(%error, "auth request failed");
                (StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

/// Resolves a bearer token to a user.
pub struct Authenticator {
    engine: Arc<Engine>,
    server_token: String,
}

impl Authenticator {
    pub fn new(engine: Arc<Engine>, server_token: String) -> Self {
        Self {
            engine,
            server_token,
        }
    }

    /// Whether `bearer` is the machine credential. Runners need exactly this.
    pub fn is_server_token(&self, bearer: &str) -> bool {
        same_token(&self.server_token, bearer)
    }

    pub async fn resolve(&self, bearer: &str) -> anyhow::Result<Option<CurrentUser>> {
        if bearer.is_empty() {
            return Ok(None);
        }
        let db = &self.engine.db;
        if self.is_server_token(bearer) {
            return Ok(Some(CurrentUser {
                id: db.local_user_id().await?,
            }));
        }
        let hash = sha256_hex(bearer.as_bytes());
        // A person who is no longer in any workspace has no access, whatever
        // credential they still hold.
        let user = match SessionService::new(db).user_of(&hash, unix_now()).await? {
            Some(id) => Some(id),
            None => ApiTokenService::new(db).user_of(&hash).await?,
        };
        Ok(user.map(|id| CurrentUser { id }))
    }
}

pub fn bearer(headers: &HeaderMap) -> &str {
    headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default()
}

fn unix_now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn new_token(prefix: &str) -> String {
    let mut bytes = [0u8; 32];
    rand::rng().fill_bytes(&mut bytes);
    format!("{prefix}{}", hex::encode(bytes))
}

// --- the person a form describes ------------------------------------------

struct Profile {
    name: String,
    email: String,
    password: String,
}

fn profile(name: &str, email: &str, password: &str) -> Result<Profile, AuthError> {
    let name = name.trim();
    let email = email.trim().to_lowercase();
    if name.is_empty() {
        return Err(AuthError::Invalid("a name is required".into()));
    }
    if name.chars().count() > MAX_NAME_LENGTH || email.len() > MAX_EMAIL_LENGTH {
        return Err(AuthError::Invalid("that name or email is too long".into()));
    }
    if !email.contains('@') {
        return Err(AuthError::Invalid("that is not an email address".into()));
    }
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(AuthError::Invalid(format!(
            "a password needs at least {MIN_PASSWORD_LENGTH} characters"
        )));
    }
    if password.chars().count() > MAX_PASSWORD_LENGTH {
        return Err(AuthError::Invalid(format!(
            "a password can have at most {MAX_PASSWORD_LENGTH} characters"
        )));
    }
    Ok(Profile {
        name: name.to_string(),
        email,
        password: password.to_string(),
    })
}

#[cfg(test)]
mod tests;
