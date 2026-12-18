//! Tenant Owner transfer (W7-4b): exactly one active Owner moves to a member.

use super::{require_perm, SharedCatalog, SharedInvalidation, SharedUsers};
use crate::catalog::{MembershipStatus, UserTenantMembership};
use axum::extract::{Path, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferError {
    TargetNotMember,
    AlreadyOwner,
    NoOwner,
    MultipleOwners,
}

impl TransferError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::TargetNotMember => "owner_transfer_target_not_member",
            Self::AlreadyOwner => "owner_transfer_already_owner",
            Self::NoOwner => "owner_transfer_no_owner",
            Self::MultipleOwners => "owner_transfer_multiple_owners",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferPlan {
    pub tenant_id: String,
    pub from_user_id: String,
    pub to_user_id: String,
}

fn owner_ids(tenant_id: &str) -> Vec<String> {
    vec![crate::owner::owner_role_id(tenant_id)]
}

/// Fail closed on anomalies: a tenant must have exactly one active Owner.
pub fn plan_transfer(
    tenant_id: &str,
    memberships: &[UserTenantMembership],
    to_user_id: &str,
) -> Result<TransferPlan, TransferError> {
    let owners = owner_ids(tenant_id);
    let target = memberships.iter().find(|membership| {
        membership.user_id == to_user_id
            && membership.status == MembershipStatus::Active
            && membership.tenant_id.as_deref() == Some(tenant_id)
    });
    let Some(target) = target else {
        return Err(TransferError::TargetNotMember);
    };
    let holders: Vec<&UserTenantMembership> = memberships
        .iter()
        .filter(|membership| {
            membership.status == MembershipStatus::Active
                && membership.tenant_id.as_deref() == Some(tenant_id)
                && membership
                    .role_ids
                    .iter()
                    .any(|role_id| owners.contains(role_id))
        })
        .collect();
    if target
        .role_ids
        .iter()
        .any(|role_id| owners.contains(role_id))
    {
        return Err(TransferError::AlreadyOwner);
    }
    match holders.as_slice() {
        [] => Err(TransferError::NoOwner),
        [single] => Ok(TransferPlan {
            tenant_id: tenant_id.to_string(),
            from_user_id: single.user_id.clone(),
            to_user_id: to_user_id.to_string(),
        }),
        _ => Err(TransferError::MultipleOwners),
    }
}

#[derive(Debug, Deserialize)]
pub(super) struct TransferRequest {
    pub user_id: String,
}

async fn transfer(
    user: &CurrentUser,
    tenant_id: String,
    to_user_id: String,
    catalog: &dyn crate::catalog::CatalogStore,
    users: &dyn forge_auth::UserDirectory,
    inv: &dyn forge_kernel::core::SessionInvalidation,
    audit: &dyn forge_admin_runtime::AuditSink,
) -> Result<Value, WebError> {
    require_perm(user, "system.tenant.update")?;
    if catalog
        .get_tenant(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?
        .is_none()
    {
        return Err(WebError::NotFound);
    }
    let to_user_id = to_user_id.trim().to_string();
    let memberships = catalog
        .list_memberships_for_tenant(tenant_id.clone())
        .await
        .map_err(WebError::Internal)?;
    let plan = plan_transfer(&tenant_id, &memberships, &to_user_id)
        .map_err(|error| WebError::BadRequest(error.code().into()))?;
    crate::owner::ensure_owner_role(catalog, &tenant_id)
        .await
        .map_err(WebError::Internal)?;
    let owner_role = crate::owner::owner_role_id(&tenant_id);
    let mut next = Vec::with_capacity(2);
    for membership in memberships {
        if membership.user_id == plan.from_user_id {
            let mut updated = membership.clone();
            updated.role_ids.retain(|role_id| *role_id != owner_role);
            next.push(updated);
        } else if membership.user_id == plan.to_user_id {
            let mut updated = membership.clone();
            if !updated.role_ids.contains(&owner_role) {
                updated.role_ids.push(owner_role.clone());
            }
            next.push(updated);
        }
    }
    for membership in &next {
        catalog
            .save_membership(membership.clone())
            .await
            .map_err(WebError::Internal)?;
        crate::authz_sync::refresh_membership(catalog, membership)
            .await
            .map_err(WebError::Internal)?;
    }
    for membership in &next {
        crate::authz_sync::refresh_account_authz(catalog, users, inv, &membership.user_id)
            .await
            .map_err(WebError::Internal)?;
        let _ = inv.revoke_user_sessions(&membership.user_id).await;
    }
    append_audit(
        audit,
        Some(&user.user.id),
        "system.tenant.owner",
        Some(&tenant_id),
        "transfer",
        Some(json!({ "owner_user_id": plan.from_user_id })),
        Some(json!({ "owner_user_id": plan.to_user_id })),
    )
    .await?;
    Ok(json!({
        "ok": true,
        "tenant": tenant_id,
        "from_user_id": plan.from_user_id,
        "to_user_id": plan.to_user_id,
    }))
}

pub(super) async fn transfer_owner(
    user: CurrentUser,
    Path(id): Path<String>,
    State(catalog): State<SharedCatalog>,
    State(users): State<SharedUsers>,
    State(inv): State<SharedInvalidation>,
    State(audit): State<SharedAudit>,
    Json(request): Json<TransferRequest>,
) -> Result<Json<Value>, WebError> {
    let value = transfer(
        &user,
        id,
        request.user_id,
        catalog.as_ref(),
        users.as_ref(),
        inv.as_ref(),
        audit.as_ref(),
    )
    .await?;
    Ok(Json(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::{
        active_membership, MembershipStore, MemoryCatalog, TenantRecord, TenantStatus, TenantStore,
    };
    use crate::routes::{SharedCatalog, SharedInvalidation, SharedUsers};
    use axum::extract::State;
    use forge_admin_runtime::MemoryAuditLog;
    use forge_auth::{MemoryUserDirectory, UserDirectory};
    use forge_kernel::core::{AttrMap, Identity};
    use std::sync::Arc;

    fn membership(user: &str, tenant: &str, roles: &[&str]) -> UserTenantMembership {
        let mut row = active_membership(
            user,
            tenant,
            roles.iter().map(|r| r.to_string()).collect(),
            None,
        );
        row.status = MembershipStatus::Active;
        row
    }

    fn owner_role(tenant: &str) -> String {
        crate::owner::owner_role_id(tenant)
    }

    #[test]
    fn plan_requires_exactly_one_owner_and_a_real_member() {
        let owner = owner_role("t1");
        let rows = vec![
            membership("alice", "t1", &[owner.as_str()]),
            membership("bob", "t1", &[]),
        ];
        let plan = plan_transfer("t1", &rows, "bob").expect("transfer");
        assert_eq!(plan.from_user_id, "alice");
        assert_eq!(plan.to_user_id, "bob");

        assert_eq!(
            plan_transfer("t1", &rows, "alice").unwrap_err(),
            TransferError::AlreadyOwner
        );
        assert_eq!(
            plan_transfer("t1", &rows, "carol").unwrap_err(),
            TransferError::TargetNotMember
        );
        let no_owner = vec![membership("bob", "t1", &[])];
        assert_eq!(
            plan_transfer("t1", &no_owner, "bob").unwrap_err(),
            TransferError::NoOwner
        );
        let two_owners = vec![
            membership("alice", "t1", &[owner.as_str()]),
            membership("bob", "t1", &[owner.as_str()]),
            membership("carol", "t1", &[]),
        ];
        assert_eq!(
            plan_transfer("t1", &two_owners, "carol").unwrap_err(),
            TransferError::MultipleOwners
        );
    }

    fn actor() -> CurrentUser {
        CurrentUser {
            session_id: "sid".into(),
            user: forge_auth::UserAccount {
                id: "root".into(),
                username: "root".into(),
                password: "x".into(),
                status: forge_auth::UserStatus::Active,
                permissions: vec!["system.tenant.update".into()],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: true,
            },
            identity: Identity::default(),
            tenant: forge_auth::TenantBinding::Global,
            product_id: None,
            effective_permissions: None,
        }
    }

    async fn seeded() -> (SharedCatalog, SharedUsers, SharedInvalidation) {
        let catalog = MemoryCatalog::new();
        let now = forge_auth::unix_now();
        catalog
            .save_tenant(TenantRecord {
                id: "t1".into(),
                name: "t1".into(),
                status: TenantStatus::Active,
                description: None,
                created_at: now,
                updated_at: now,
            })
            .await
            .unwrap();
        let owner = owner_role("t1");
        catalog
            .save_membership(membership("alice", "t1", &[owner.as_str()]))
            .await
            .unwrap();
        catalog
            .save_membership(membership("bob", "t1", &[]))
            .await
            .unwrap();
        let users = Arc::new(MemoryUserDirectory::new());
        for id in ["alice", "bob"] {
            let mut account = forge_auth::UserAccount {
                id: id.into(),
                username: id.into(),
                password: "x".into(),
                status: forge_auth::UserStatus::Active,
                permissions: vec![],
                perm_version: 1,
                deleted: false,
                attrs: AttrMap::new(),
                allowed_entries: vec![],
                locale: "en-US".into(),
                is_super_admin: false,
            };
            account.attrs.insert("tenant", "t1");
            users.save(account).await.unwrap();
        }
        let inv: SharedInvalidation = Arc::new(forge_kernel::core::NoopSessionInvalidation);
        (Arc::new(catalog), users, inv)
    }

    #[tokio::test]
    async fn transfer_moves_the_owner_role_and_audits_it() {
        let (catalog, users, inv) = seeded().await;
        let audit = MemoryAuditLog::shared();
        let out = transfer_owner(
            actor(),
            Path("t1".into()),
            State(catalog.clone()),
            State(users.clone()),
            State(inv.clone()),
            State(audit.clone() as SharedAudit),
            Json(TransferRequest {
                user_id: "bob".into(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(out.0["from_user_id"], "alice");
        assert_eq!(out.0["to_user_id"], "bob");

        let owner = owner_role("t1");
        let alice = catalog
            .get_membership("alice".into(), "t1".into())
            .await
            .unwrap()
            .unwrap();
        let bob = catalog
            .get_membership("bob".into(), "t1".into())
            .await
            .unwrap()
            .unwrap();
        assert!(!alice.role_ids.contains(&owner));
        assert!(bob.role_ids.contains(&owner));

        let entries = audit.entries();
        assert!(entries
            .iter()
            .any(|entry| entry.action == "transfer" && entry.resource_id == "system.tenant.owner"));

        // A second transfer to the same target fails closed.
        let error = transfer_owner(
            actor(),
            Path("t1".into()),
            State(catalog.clone()),
            State(users),
            State(inv),
            State(audit as SharedAudit),
            Json(TransferRequest {
                user_id: "bob".into(),
            }),
        )
        .await
        .unwrap_err();
        assert!(format!("{error:?}").contains("owner_transfer_already_owner"));
    }
}
