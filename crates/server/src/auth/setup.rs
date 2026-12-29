//! The setup link: the token that lets the first owner take over the local
//! user, and `create_owner`, the same step from the command line.

use super::passwords::hash_password_off_thread;
use super::sessions::create_session;
use super::{new_token, profile, unix_now, AuthError, Profile};
use crate::api::same_token;
use crate::db::{sha256_hex, Db};
use crate::services::{SettingService, UserService};
use sea_orm::TransactionTrait;
use uuid::Uuid;

const SETUP_TTL_SECONDS: i64 = 30 * 60;

/// True until somebody has a password: the server is waiting for its owner.
pub async fn needs_setup(db: &Db) -> anyhow::Result<bool> {
    Ok(!UserService::new(db).any_with_password().await?)
}

/// Mints the single-use setup token (replacing any earlier one) and returns it.
/// Only its hash is stored; the link carries the raw value.
pub async fn issue_setup_token(db: &Db) -> anyhow::Result<String> {
    let token = new_token("hsetup_");
    SettingService::new(db)
        .set("setup_token", &sha256_hex(token.as_bytes()))
        .await?;
    SettingService::new(db)
        .set(
            "setup_expires_at",
            &(unix_now() + SETUP_TTL_SECONDS).to_string(),
        )
        .await?;
    Ok(token)
}

pub(super) async fn setup_token_is_live(db: &Db, token: &str) -> anyhow::Result<bool> {
    let stored = SettingService::new(db).get("setup_token").await?;
    let expires: i64 = SettingService::new(db)
        .get("setup_expires_at")
        .await?
        .and_then(|raw| raw.parse().ok())
        .unwrap_or(0);
    Ok(needs_setup(db).await?
        && expires > unix_now()
        && stored.is_some_and(|hash| same_token(&hash, &sha256_hex(token.as_bytes()))))
}

/// Spends the setup token: the local `you` user becomes the first owner, with a
/// name, email and password, and keeps its id so its issues and comments stay.
pub(super) async fn complete_setup(
    db: &Db,
    token: &str,
    person: Profile,
) -> Result<(Uuid, String), AuthError> {
    if !setup_token_is_live(db, token).await? {
        return Err(AuthError::Forbidden(
            "the setup link is invalid, used or expired".into(),
        ));
    }
    // Hash first: a failure here leaves the link unspent.
    let password_hash = hash_password_off_thread(person.password.clone()).await?;
    let tx = db.orm.begin().await?;
    // Deleting the stored hash is the single-use latch: only one request wins it.
    // It shares a transaction with the update, so a failed update gives it back.
    let spent = SettingService::take_in(&tx, "setup_token", &sha256_hex(token.as_bytes())).await?;
    if !spent {
        return Err(AuthError::Forbidden("the setup link was just used".into()));
    }
    let user = db.local_user_id().await?;
    UserService::set_profile_in(&tx, user, &person.name, &person.email, &password_hash).await?;
    tx.commit().await?;
    let session = create_session(db, user).await?;
    Ok((user, session))
}

/// The command-line way to set up a headless server: takes over the local user
/// as the first owner, exactly as the setup link does, and refuses once a
/// password exists.
pub async fn create_owner(
    db: &Db,
    name: &str,
    email: &str,
    password: &str,
) -> Result<(), AuthError> {
    let person = profile(name, email, password)?;
    if !needs_setup(db).await? {
        return Err(AuthError::Forbidden(
            "this server already has an owner; invite people from Settings → Members".into(),
        ));
    }
    let token = issue_setup_token(db).await?;
    complete_setup(db, &token, person).await?;
    Ok(())
}
