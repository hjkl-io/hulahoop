//! Members and what they hold: roles, removal, sign-out and personal API
//! tokens.

use super::{new_token, unix_now, AuthError, MAX_NAME_LENGTH, ROLES};
use crate::db::{sha256_hex, Db};
use crate::services::{ApiTokenService, MemberService, SessionService};
use uuid::Uuid;

/// Fails unless `user` owns `workspace`.
pub async fn require_owner(db: &Db, user: Uuid, workspace: Uuid) -> Result<(), AuthError> {
    match MemberService::new(db)
        .role(workspace, user)
        .await?
        .as_deref()
    {
        Some("owner") => Ok(()),
        _ => Err(AuthError::Forbidden("only an owner can do that".into())),
    }
}

/// Changes a member's role. A workspace never loses its last owner; making an
/// owner an owner again is a no-op, not a refusal.
pub async fn set_member_role(
    db: &Db,
    actor: Uuid,
    workspace: Uuid,
    user: Uuid,
    role: &str,
) -> Result<(), AuthError> {
    require_owner(db, actor, workspace).await?;
    if !ROLES.contains(&role) {
        return Err(AuthError::Invalid("a role is owner or member".into()));
    }
    if role != "owner" {
        refuse_machine_account(db, user).await?;
    }
    let changed = MemberService::new(db)
        .set_role(workspace, user, role)
        .await?;
    if !changed {
        return Err(refused_change(db, workspace, user).await?);
    }
    Ok(())
}

pub async fn remove_member(
    db: &Db,
    actor: Uuid,
    workspace: Uuid,
    user: Uuid,
) -> Result<(), AuthError> {
    require_owner(db, actor, workspace).await?;
    refuse_machine_account(db, user).await?;
    let removed = MemberService::new(db).remove(workspace, user).await?;
    if !removed {
        return Err(refused_change(db, workspace, user).await?);
    }
    revoke_credentials(db, user).await?;
    Ok(())
}

/// The server token acts as the oldest user. Taking that user out of the owners
/// would leave the machine with no one to act as and no way back.
async fn refuse_machine_account(db: &Db, user: Uuid) -> Result<(), AuthError> {
    if db.local_user_id().await? == user {
        return Err(AuthError::Forbidden(
            "the first user is the machine account the server token acts as; it stays an owner"
                .into(),
        ));
    }
    Ok(())
}

/// Explains why a guarded change touched no row.
async fn refused_change(db: &Db, workspace: Uuid, user: Uuid) -> anyhow::Result<AuthError> {
    let is_member = MemberService::new(db).is_member(workspace, user).await?;
    Ok(if is_member {
        AuthError::Forbidden("a workspace needs at least one owner".into())
    } else {
        AuthError::Invalid("that person is not a member".into())
    })
}

/// Ends every session and personal token of `user`, so leaving the workspace
/// takes effect now and not when a credential happens to expire.
async fn revoke_credentials(db: &Db, user: Uuid) -> anyhow::Result<()> {
    SessionService::new(db).end_all_of(user).await?;
    ApiTokenService::new(db).revoke_all_of(user).await?;
    Ok(())
}

/// Signs out: forgets the session `bearer` names. Anything else changes nothing.
pub async fn sign_out(db: &Db, bearer: &str) -> anyhow::Result<()> {
    SessionService::new(db)
        .end(&sha256_hex(bearer.as_bytes()))
        .await
}

/// Drops sessions past their expiry, so the table does not grow for ever.
pub async fn purge_expired_sessions(db: &Db) -> anyhow::Result<u64> {
    SessionService::new(db).purge_expired(unix_now()).await
}

/// Creates a personal API token; the raw value is shown once, only its hash is kept.
pub async fn create_api_token(
    db: &Db,
    user: Uuid,
    name: &str,
) -> Result<(Uuid, String), AuthError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(AuthError::Invalid("a token needs a name".into()));
    }
    if name.chars().count() > MAX_NAME_LENGTH {
        return Err(AuthError::Invalid("that token name is too long".into()));
    }
    let token = new_token("hat_");
    let id = ApiTokenService::new(db)
        .create(user, name, &sha256_hex(token.as_bytes()))
        .await?;
    Ok((id, token))
}

/// Revokes one of the user's own tokens; someone else's id changes nothing.
pub async fn revoke_api_token(db: &Db, user: Uuid, id: Uuid) -> Result<bool, AuthError> {
    Ok(ApiTokenService::new(db).revoke(id, user).await?)
}
