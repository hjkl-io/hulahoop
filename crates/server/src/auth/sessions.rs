//! Sessions and the ways in: sign-in, sign-up, the registration mode and
//! invites.

use super::members::require_owner;
use super::passwords::{hash_password_off_thread, verify_password_off_thread, DUMMY_HASH};
use super::{
    new_token, unix_now, AuthError, Profile, MAX_EMAIL_LENGTH, MAX_PASSWORD_LENGTH,
    REGISTRATION_MODES, ROLES,
};
use crate::db::{sha256_hex, Db};
use crate::services::users::Login;
use crate::services::{
    InviteService, MemberService, SessionService, SettingService, UserService, WorkspaceService,
};
use sea_orm::{DatabaseTransaction, TransactionTrait};
use uuid::Uuid;

const INVITE_TTL_SECONDS: i64 = 7 * 24 * 60 * 60;
const SESSION_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;

pub(super) async fn create_session(db: &Db, user: Uuid) -> anyhow::Result<String> {
    let token = new_token("hs_");
    SessionService::new(db)
        .create(
            &sha256_hex(token.as_bytes()),
            user,
            unix_now() + SESSION_TTL_SECONDS,
        )
        .await?;
    Ok(token)
}

pub(super) async fn login(db: &Db, email: &str, password: &str) -> Result<String, AuthError> {
    if email.len() > MAX_EMAIL_LENGTH || password.chars().count() > MAX_PASSWORD_LENGTH {
        return Err(AuthError::Invalid(
            "that email or password is too long".into(),
        ));
    }
    let account = UserService::new(db)
        .login(&email.trim().to_lowercase())
        .await?;
    let stored = account
        .as_ref()
        .and_then(|account| account.password_hash.clone())
        .unwrap_or_else(|| DUMMY_HASH.clone());
    let verified = verify_password_off_thread(password.to_string(), stored).await?;
    match account {
        Some(account) if verified => Ok(create_session(db, account.id).await?),
        _ => Err(AuthError::Unauthorized),
    }
}

pub async fn registration(db: &Db) -> anyhow::Result<String> {
    Ok(SettingService::new(db)
        .get("registration")
        .await?
        .unwrap_or_else(|| "closed".into()))
}

pub async fn set_registration(db: &Db, mode: &str) -> anyhow::Result<()> {
    anyhow::ensure!(
        REGISTRATION_MODES.contains(&mode),
        "registration is one of closed, invite or open"
    );
    SettingService::new(db).set("registration", mode).await
}

/// The workspace new people join. A server has one workspace in practice; the
/// oldest is the one every existing client already shows.
pub async fn primary_workspace(db: &Db) -> anyhow::Result<Uuid> {
    WorkspaceService::new(db).primary().await
}

pub(super) async fn signup(
    db: &Db,
    person: Profile,
    invite: Option<&str>,
) -> Result<String, AuthError> {
    let invite = invite.map(str::trim).filter(|i| !i.is_empty());
    let workspace = primary_workspace(db).await?;
    if invite.is_none() && registration(db).await? != "open" {
        return Err(AuthError::Forbidden("registration is closed".into()));
    }
    // Someone removed from the workspace keeps their account; an invite plus
    // their own password brings them back instead of colliding on the email.
    let returning = match invite {
        Some(_) => returning_user(db, &person).await?,
        None => None,
    };
    // Hashing takes a fraction of a second; doing it before the transaction keeps
    // the database's one writer free for runners in the meantime.
    let password_hash = hash_password_off_thread(person.password.clone()).await?;
    let tx = db.orm.begin().await?;
    let role = match invite {
        Some(invite) => spend_invite(&tx, invite).await?,
        None => "member".to_string(),
    };
    let id = match returning {
        Some(id) => id,
        None => insert_user(&tx, &person, password_hash).await?,
    };
    // An invite can promote a returning person but never lowers a role they
    // already hold; demotions go through `set_member_role` and its guards.
    MemberService::join_in(&tx, workspace, id, &role).await?;
    tx.commit().await?;
    Ok(create_session(db, id).await?)
}

/// The existing account behind `person`'s email, when they proved it with the
/// password. A wrong password gets the same answer as a taken email.
async fn returning_user(db: &Db, person: &Profile) -> Result<Option<Uuid>, AuthError> {
    let Some(Login {
        id,
        password_hash: hash,
    }) = UserService::new(db).login(&person.email).await?
    else {
        return Ok(None);
    };
    let known = match hash {
        Some(hash) => verify_password_off_thread(person.password.clone(), hash).await?,
        None => false,
    };
    if known {
        Ok(Some(id))
    } else {
        Err(taken_email())
    }
}

fn taken_email() -> AuthError {
    // The same answer a closed door gives, so the form does not say who
    // already has an account.
    AuthError::Forbidden("could not sign up with those details".into())
}

async fn insert_user(
    tx: &DatabaseTransaction,
    person: &Profile,
    password_hash: String,
) -> Result<Uuid, AuthError> {
    UserService::create_in(tx, &person.name, &person.email, &password_hash)
        .await?
        .ok_or_else(taken_email)
}

// --- invites ---------------------------------------------------------------

/// A single-use invite link token; only an owner may mint one.
pub async fn create_invite(db: &Db, owner: Uuid, role: &str) -> Result<String, AuthError> {
    require_owner(db, owner, primary_workspace(db).await?).await?;
    if !ROLES.contains(&role) {
        return Err(AuthError::Invalid("a role is owner or member".into()));
    }
    let token = new_token("hinv_");
    InviteService::new(db)
        .create(
            &sha256_hex(token.as_bytes()),
            role,
            owner,
            unix_now() + INVITE_TTL_SECONDS,
        )
        .await?;
    Ok(token)
}

/// Marks an invite used and returns the role it grants. The `used_at is null`
/// condition makes the spend atomic, so two sign-ups cannot share one invite.
async fn spend_invite(tx: &DatabaseTransaction, invite: &str) -> Result<String, AuthError> {
    let hash = sha256_hex(invite.as_bytes());
    let role = InviteService::spend_in(tx, &hash, unix_now()).await?;
    role.ok_or_else(|| AuthError::Forbidden("the invite is invalid, used or expired".into()))
}
