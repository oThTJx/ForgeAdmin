//! Platform-user invite (control shell, design §5.1 / Task 26).

use super::{
    public_user, require_perm, write_user_membership, SharedCatalog, SharedHasher, SharedUsers,
};
use crate::catalog::{MembershipStatus, RoleScope};
use crate::platform_invite::SharedPlatformInviteLedger;
use crate::routes::system::roles::ensure_actor_deployment_menu_subset;
use crate::tenant::{is_platform_domain_actor, is_super_admin_actor, validate_deployment_role_ids};
use axum::extract::State;
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::{CurrentUser, UserAccount, UserStatus};
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

const INVITE_PERM: &str = "platform.users.invite";
/// Activation tokens live long enough for Task 36 email delivery (7 days).
const INVITE_TTL_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Deserialize)]
pub(crate) struct PlatformInviteBody {
    pub email: String,
    #[serde(default)]
    pub role_ids: Vec<String>,
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub is_super_admin: Option<bool>,
}

/// Invite or attach a deployment principal by email (control shell only).
pub(crate) async fn invite_platform_user(
    user: CurrentUser,
    State(users): State<SharedUsers>,
    State(hasher): State<SharedHasher>,
    State(catalog): State<SharedCatalog>,
    State(audit): State<SharedAudit>,
    State(invites): State<SharedPlatformInviteLedger>,
    Json(body): Json<PlatformInviteBody>,
) -> Result<Json<Value>, WebError> {
    require_perm(&user, INVITE_PERM)?;
    if !is_platform_domain_actor(&user) {
        return Err(WebError::Forbidden("control_shell_required".into()));
    }
    let email = normalize_email(&body.email);
    if email.is_empty() || !email.contains('@') {
        return Err(WebError::BadRequest("invalid_email".into()));
    }
    let set_super = body.is_super_admin.unwrap_or(false);
    if set_super && !is_super_admin_actor(&user) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }

    validate_deployment_role_ids(catalog.as_ref(), &body.role_ids)
        .await
        .map_err(WebError::BadRequest)?;
    ensure_actor_covers_roles(&user, catalog.as_ref(), &body.role_ids).await?;

    let existing = find_by_email(users.as_ref(), &email).await?;
    let (account, created) = match existing {
        Some(account) => {
            prepare_existing_invitee(&user, catalog.as_ref(), &account, set_super).await?;
            let mut account = account;
            if set_super && !account.is_super_admin {
                account.is_super_admin = true;
                account.perm_version = account.perm_version.saturating_add(1);
            }
            account.attrs.insert("email", email.as_str());
            users.save(account.clone()).await.map_err(WebError::from)?;
            (account, false)
        }
        None => {
            let account = create_invitee_account(
                users.as_ref(),
                hasher.as_ref(),
                &email,
                body.username.as_deref(),
                set_super,
            )
            .await?;
            (account, true)
        }
    };

    let (permissions, _) =
        crate::authz_sync::resolve_platform_user_authz(catalog.as_ref(), &body.role_ids)
            .await
            .map_err(WebError::Internal)?;
    let membership = write_user_membership(
        catalog.as_ref(),
        &account.id,
        RoleScope::Deployment,
        None,
        body.role_ids.clone(),
        None,
        permissions.clone(),
    )
    .await?;

    // Keep the directory permissions in sync with the membership write.
    let mut account = account;
    if account.permissions != permissions {
        account.permissions = permissions;
        account.perm_version = account.perm_version.saturating_add(1);
        users.save(account.clone()).await.map_err(WebError::from)?;
    }

    let issued = if created {
        Some(
            invites
                .enqueue_activation(
                    &email,
                    &account.id,
                    Some(forge_auth::unix_now().saturating_add(INVITE_TTL_SECS)),
                )
                .await
                .map_err(WebError::Internal)?,
        )
    } else {
        None
    };
    let invitation_id = issued.as_ref().map(|issued| issued.token.id.clone());

    append_audit(
        &*audit,
        Some(&user.user.id),
        "system.users",
        Some(&account.id),
        if created { "invite_create" } else { "invite" },
        None,
        Some(json!({
            "email": email,
            "role_ids": body.role_ids,
            "invitation_id": invitation_id,
        })),
    )
    .await?;

    Ok(Json(json!({
        "data": public_user(&account, Some(&membership)),
        "invitation_id": invitation_id,
        "created": created,
    })))
}

async fn ensure_actor_covers_roles(
    user: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    role_ids: &[String],
) -> Result<(), WebError> {
    if is_super_admin_actor(user) {
        return Ok(());
    }
    let menus = catalog.list_menus().await.map_err(WebError::Internal)?;
    let mut menu_ids = Vec::new();
    for role_id in role_ids {
        if let Some(role) = catalog
            .get_platform_role(role_id.clone())
            .await
            .map_err(WebError::Internal)?
        {
            menu_ids.extend(role.menu_ids);
        }
    }
    ensure_actor_deployment_menu_subset(user, catalog, &menus, &menu_ids).await
}

async fn prepare_existing_invitee(
    actor: &CurrentUser,
    catalog: &dyn crate::catalog::CatalogStore,
    account: &UserAccount,
    set_super: bool,
) -> Result<(), WebError> {
    if account.deleted {
        return Err(WebError::BadRequest("user_deleted".into()));
    }
    if account.status == UserStatus::Disabled {
        return Err(WebError::BadRequest("user_disabled".into()));
    }
    if account.is_super_admin && !is_super_admin_actor(actor) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    if set_super && !is_super_admin_actor(actor) {
        return Err(WebError::Forbidden("platform_admin_required".into()));
    }
    let memberships = catalog
        .list_memberships_for_user(account.id.clone())
        .await
        .map_err(WebError::Internal)?;
    let has_tenant = memberships.iter().any(|m| {
        m.status == MembershipStatus::Active
            && m.scope == RoleScope::Tenant
            && m.tenant_id.is_some()
    });
    if has_tenant {
        return Err(WebError::BadRequest("tenant_member_forbidden".into()));
    }
    Ok(())
}

async fn create_invitee_account(
    users: &dyn forge_auth::UserDirectory,
    hasher: &dyn forge_auth::PasswordHasher,
    email: &str,
    username: Option<&str>,
    is_super_admin: bool,
) -> Result<UserAccount, WebError> {
    let username = resolve_username(users, email, username).await?;
    let password = hasher
        .hash(&format!("invite-{}", Uuid::new_v4()))
        .map_err(WebError::from)?;
    let mut attrs = forge_kernel::core::AttrMap::new();
    attrs.insert("email", email);
    attrs.insert("must_change_password", "true");
    attrs.insert("pending_activation", "true");
    let account = UserAccount {
        id: Uuid::new_v4().to_string(),
        username,
        password,
        status: UserStatus::Active,
        permissions: Vec::new(),
        perm_version: 1,
        deleted: false,
        attrs,
        allowed_entries: vec!["admin".into()],
        locale: "zh-CN".into(),
        is_super_admin,
    };
    users.save(account.clone()).await.map_err(WebError::from)?;
    Ok(account)
}

async fn resolve_username(
    users: &dyn forge_auth::UserDirectory,
    email: &str,
    requested: Option<&str>,
) -> Result<String, WebError> {
    let base = requested
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| {
            email
                .split('@')
                .next()
                .unwrap_or("user")
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect::<String>()
        });
    let base = if base.is_empty() {
        "user".to_string()
    } else {
        base
    };
    if users
        .find_by_username(&base)
        .await
        .map_err(WebError::from)?
        .is_none()
    {
        return Ok(base);
    }
    for n in 2..1000 {
        let candidate = format!("{base}{n}");
        if users
            .find_by_username(&candidate)
            .await
            .map_err(WebError::from)?
            .is_none()
        {
            return Ok(candidate);
        }
    }
    Err(WebError::Conflict("username already exists".into()))
}

async fn find_by_email(
    users: &dyn forge_auth::UserDirectory,
    email: &str,
) -> Result<Option<UserAccount>, WebError> {
    users.find_by_email(email).await.map_err(WebError::from)
}

fn normalize_email(raw: &str) -> String {
    raw.trim().to_lowercase()
}
