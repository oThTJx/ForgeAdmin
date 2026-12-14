//! Host-owned AudienceResolver over system catalog + user directory.

use forge_auth::UserDirectory;
use forge_module_messaging_api::{ApiError, Audience, AudienceResolver, MsgFuture};
use forge_module_system::{dept_scope, CatalogStore};
use std::collections::HashSet;
use std::sync::Arc;

pub struct CatalogAudienceResolver {
    users: Arc<dyn UserDirectory>,
    catalog: Arc<dyn CatalogStore>,
}

impl CatalogAudienceResolver {
    pub fn new(users: Arc<dyn UserDirectory>, catalog: Arc<dyn CatalogStore>) -> Self {
        Self { users, catalog }
    }
}

fn same_tenant(account_tenant: Option<&str>, required: Option<&str>) -> bool {
    match required {
        None => true,
        Some(want) => account_tenant == Some(want),
    }
}

impl AudienceResolver for CatalogAudienceResolver {
    fn resolve_user_ids<'a>(
        &'a self,
        audience: &'a Audience,
        tenant: Option<&'a str>,
    ) -> MsgFuture<'a, Vec<String>> {
        Box::pin(async move {
            match audience {
                Audience::All => {
                    let extras = self
                        .catalog
                        .list_user_extras()
                        .await
                        .map_err(ApiError::Internal)?;
                    let mut ids = Vec::new();
                    for (id, _) in extras {
                        if let Ok(Some(account)) = self.users.find_by_id(&id).await {
                            if account.deleted {
                                continue;
                            }
                            if same_tenant(account.attrs.get("tenant"), tenant) {
                                ids.push(id);
                            }
                        }
                    }
                    ids.sort();
                    ids.dedup();
                    Ok(ids)
                }
                Audience::Users { ids } => {
                    let mut out = Vec::new();
                    for id in ids {
                        if let Ok(Some(account)) = self.users.find_by_id(id).await {
                            if account.deleted {
                                continue;
                            }
                            if same_tenant(account.attrs.get("tenant"), tenant) {
                                out.push(id.clone());
                            }
                        }
                    }
                    out.sort();
                    out.dedup();
                    Ok(out)
                }
                Audience::Roles { ids } => {
                    let want: HashSet<&str> = ids.iter().map(String::as_str).collect();
                    let extras = self
                        .catalog
                        .list_user_extras()
                        .await
                        .map_err(ApiError::Internal)?;
                    let mut out = Vec::new();
                    for (uid, extra) in extras {
                        if !extra.role_ids.iter().any(|r| want.contains(r.as_str())) {
                            continue;
                        }
                        if let Ok(Some(account)) = self.users.find_by_id(&uid).await {
                            if account.deleted {
                                continue;
                            }
                            if same_tenant(account.attrs.get("tenant"), tenant) {
                                out.push(uid);
                            }
                        }
                    }
                    out.sort();
                    out.dedup();
                    Ok(out)
                }
                Audience::Depts { ids } => {
                    // Inclusive subtree per selected root — same semantics as
                    // `PermissionPolicy::scope_by_dept` / `dept_scope::subtree_ids`.
                    let depts = self
                        .catalog
                        .list_depts()
                        .await
                        .map_err(ApiError::Internal)?;
                    // When tenant-scoped, only walk departments of that tenant.
                    let depts: Vec<_> = match tenant {
                        None => depts,
                        Some(want) => depts
                            .into_iter()
                            .filter(|d| d.tenant_id.as_deref() == Some(want))
                            .collect(),
                    };
                    let mut want = HashSet::new();
                    for root in ids {
                        for id in dept_scope::subtree_ids(&depts, root) {
                            want.insert(id);
                        }
                    }
                    let extras = self
                        .catalog
                        .list_user_extras()
                        .await
                        .map_err(ApiError::Internal)?;
                    let mut out = Vec::new();
                    for (uid, extra) in extras {
                        if !extra
                            .dept_id
                            .as_deref()
                            .map(|d| want.contains(d))
                            .unwrap_or(false)
                        {
                            continue;
                        }
                        if let Ok(Some(account)) = self.users.find_by_id(&uid).await {
                            if account.deleted {
                                continue;
                            }
                            if same_tenant(account.attrs.get("tenant"), tenant) {
                                out.push(uid);
                            }
                        }
                    }
                    out.sort();
                    out.dedup();
                    Ok(out)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_auth::{MemoryUserDirectory, UserAccount, UserStatus};
    use forge_kernel::core::AttrMap;
    use forge_module_system::{DeptRecord, DeptStore, MemoryCatalog, UserProfileExtra, UserProfileStore};

    async fn upsert_user(dir: &MemoryUserDirectory, id: &str, tenant: Option<&str>) {
        let mut attrs = AttrMap::new();
        if let Some(tenant) = tenant {
            attrs.insert("tenant", tenant);
        }
        dir.save(UserAccount {
            id: id.into(),
            username: id.into(),
            password: String::new(),
            status: UserStatus::Active,
            permissions: vec![],
            perm_version: 1,
            deleted: false,
            attrs,
            allowed_entries: vec![],
            locale: "zh-CN".into(),
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn depts_audience_includes_subtree() {
        let catalog = Arc::new(MemoryCatalog::new());
        catalog
            .save_dept(DeptRecord {
                id: "root".into(),
                parent_id: None,
                name: "root".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: None,
            })
            .await
            .unwrap();
        catalog
            .save_dept(DeptRecord {
                id: "child".into(),
                parent_id: Some("root".into()),
                name: "child".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: None,
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                "u-child".into(),
                UserProfileExtra {
                    role_ids: vec![],
                    dept_id: Some("child".into()),
                },
            )
            .await
            .unwrap();
        let users = Arc::new(MemoryUserDirectory::new());
        upsert_user(&users, "u-child", None).await;
        let resolver = CatalogAudienceResolver::new(users, catalog);
        let ids = resolver
            .resolve_user_ids(
                &Audience::Depts {
                    ids: vec!["root".into()],
                },
                None,
            )
            .await
            .unwrap();
        assert_eq!(ids, vec!["u-child".to_string()]);
    }

    #[tokio::test]
    async fn all_audience_respects_tenant_filter() {
        let catalog = Arc::new(MemoryCatalog::new());
        catalog
            .set_user_extra("a1".into(), UserProfileExtra::default())
            .await
            .unwrap();
        catalog
            .set_user_extra("b1".into(), UserProfileExtra::default())
            .await
            .unwrap();
        let users = Arc::new(MemoryUserDirectory::new());
        upsert_user(&users, "a1", Some("a")).await;
        upsert_user(&users, "b1", Some("b")).await;
        let resolver = CatalogAudienceResolver::new(users, catalog);
        let ids = resolver
            .resolve_user_ids(&Audience::All, Some("a"))
            .await
            .unwrap();
        assert_eq!(ids, vec!["a1".to_string()]);
    }
}
