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

impl AudienceResolver for CatalogAudienceResolver {
    fn resolve_user_ids<'a>(&'a self, audience: &'a Audience) -> MsgFuture<'a, Vec<String>> {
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
                            if !account.deleted {
                                ids.push(id);
                            }
                        }
                    }
                    ids.sort();
                    ids.dedup();
                    Ok(ids)
                }
                Audience::Users { ids } => Ok(ids.clone()),
                Audience::Roles { ids } => {
                    let want: HashSet<&str> = ids.iter().map(String::as_str).collect();
                    let extras = self
                        .catalog
                        .list_user_extras()
                        .await
                        .map_err(ApiError::Internal)?;
                    let mut out = Vec::new();
                    for (uid, extra) in extras {
                        if extra.role_ids.iter().any(|r| want.contains(r.as_str())) {
                            out.push(uid);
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
                        if extra
                            .dept_id
                            .as_deref()
                            .map(|d| want.contains(d))
                            .unwrap_or(false)
                        {
                            out.push(uid);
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
    use forge_auth::MemoryUserDirectory;
    use forge_module_system::{DeptRecord, MemoryCatalog, UserProfileExtra};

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
                sort: 1,
                status: "active".into(),
                tenant_id: None,
            })
            .await
            .unwrap();
        catalog
            .set_user_extra(
                "u-root".into(),
                UserProfileExtra {
                    role_ids: vec![],
                    dept_id: Some("root".into()),
                },
            )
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
        catalog
            .set_user_extra(
                "u-other".into(),
                UserProfileExtra {
                    role_ids: vec![],
                    dept_id: Some("other".into()),
                },
            )
            .await
            .unwrap();

        let resolver = CatalogAudienceResolver::new(Arc::new(MemoryUserDirectory::new()), catalog);
        let ids = resolver
            .resolve_user_ids(&Audience::Depts {
                ids: vec!["root".into()],
            })
            .await
            .unwrap();
        assert_eq!(ids, vec!["u-child".to_string(), "u-root".to_string()]);
    }
}
