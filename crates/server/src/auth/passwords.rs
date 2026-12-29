//! Passwords: hashing one and checking one against its stored hash.

use std::sync::LazyLock;
use tokio::task;

/// A well-formed hash nobody's password matches. Verifying against it when an
/// email is unknown makes a failed sign-in cost the same as one with a wrong
/// password.
pub(super) static DUMMY_HASH: LazyLock<String> = LazyLock::new(|| hash_password("no such account"));

pub(super) fn hash_password(password: &str) -> String {
    password_auth::generate_hash(password)
}

/// Hashing is CPU- and memory-bound for a good fraction of a second, so it runs
/// off the async workers that serve claims, heartbeats and the log socket.
pub(super) async fn hash_password_off_thread(password: String) -> anyhow::Result<String> {
    Ok(task::spawn_blocking(move || hash_password(&password)).await?)
}

pub(super) async fn verify_password_off_thread(
    password: String,
    stored: String,
) -> anyhow::Result<bool> {
    Ok(task::spawn_blocking(move || verify_password(&password, &stored)).await?)
}

pub(super) fn verify_password(password: &str, stored: &str) -> bool {
    password_auth::verify_password(password, stored).is_ok()
}
