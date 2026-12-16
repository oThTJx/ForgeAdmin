use super::*;

impl TenantStore for MemoryCatalog {
    fn list_tenants(&self) -> CatalogFuture<'_, Vec<TenantRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.tenants.values().cloned().collect();
            v.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
            Ok(v)
        })
    }
    fn get_tenant(&self, id: String) -> CatalogFuture<'_, Option<TenantRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").tenants.get(&id).cloned()) })
    }
    fn save_tenant(&self, tenant: TenantRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .tenants
                .insert(tenant.id.clone(), tenant);
            Ok(())
        })
    }
    fn list_tenant_products(&self, tenant_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut ids: Vec<String> = g
                .tenant_products
                .iter()
                .filter(|(tenant, _)| tenant == &tenant_id)
                .map(|(_, product)| product.clone())
                .collect();
            ids.sort();
            Ok(ids)
        })
    }
    fn list_all_tenant_products(&self) -> CatalogFuture<'_, Vec<(String, String)>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut rows = g.tenant_products.clone();
            rows.sort();
            Ok(rows)
        })
    }
    fn update_tenant_with_products(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
        entitled_apps: Vec<String>,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let entitled: std::collections::BTreeSet<String> =
                entitled_apps.into_iter().collect();
            let mut removed = Vec::new();
            let mut g = self.inner.lock().expect("poison");
            g.tenants.insert(tenant.id.clone(), tenant.clone());
            g.tenant_products.retain(|(tid, _)| tid != &tenant.id);
            for product in &product_ids {
                g.tenant_products.push((tenant.id.clone(), product.clone()));
            }
            g.app_grants.retain(|row| {
                let drop = row.scope == AppGrantScope::Tenant
                    && row.tenant_id.as_deref() == Some(tenant.id.as_str())
                    && !entitled.contains(&row.app_key);
                if drop {
                    removed.push(row.clone());
                }
                !drop
            });
            Ok(removed)
        })
    }
    fn prune_tenant_grants(
        &self,
        tenant_id: String,
        entitled_apps: Vec<String>,
    ) -> CatalogFuture<'_, Vec<AppGrantRecord>> {
        Box::pin(async move {
            let entitled: std::collections::BTreeSet<String> =
                entitled_apps.into_iter().collect();
            let mut removed = Vec::new();
            let mut g = self.inner.lock().expect("poison");
            g.app_grants.retain(|row| {
                let drop = row.scope == AppGrantScope::Tenant
                    && row.tenant_id.as_deref() == Some(tenant_id.as_str())
                    && !entitled.contains(&row.app_key);
                if drop {
                    removed.push(row.clone());
                }
                !drop
            });
            Ok(removed)
        })
    }
    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").tenants.remove(&id);
            Ok(())
        })
    }
    fn provision_tenant(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
        bootstrap_user: Option<String>,
    ) -> CatalogFuture<'_, ProvisionedTenant> {
        Box::pin(async move {
            // One lock: the tenant row, its products, its cloned roles, the root
            // department and the bootstrap membership land together or not at all.
            let mut g = self.inner.lock().expect("poison");
            let tenant_id = tenant.id.clone();
            let now = now_unix_secs();
            g.tenants.insert(tenant_id.clone(), tenant.clone());
            g.tenant_products.retain(|(tid, _)| tid != &tenant_id);
            for product in &product_ids {
                g.tenant_products.push((tenant_id.clone(), product.clone()));
            }

            let mut templates: Vec<RoleTemplateRecord> =
                g.role_templates.values().cloned().collect();
            templates.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.id.cmp(&b.id)));
            let mut roles = Vec::new();
            for template in &templates {
                let role = template.clone_into_role(&tenant_id, now);
                g.roles.insert(role.id.clone(), role.clone());
                roles.push(role);
            }

            let root_dept_id = if tenant_id == forge_kernel::core::SINGLE_TENANT_ID {
                "root".to_string()
            } else {
                format!("root-{tenant_id}")
            };
            g.depts.entry(root_dept_id.clone()).or_insert(DeptRecord {
                id: root_dept_id.clone(),
                parent_id: None,
                name: "Root".into(),
                sort: 0,
                status: "active".into(),
                tenant_id: Some(tenant_id.clone()),
            });

            let bootstrap_membership = bootstrap_user.map(|user_id| {
                let role_ids: Vec<String> = roles
                    .iter()
                    .filter(|role| role.builtin)
                    .map(|role| role.id.clone())
                    .collect();
                let role_ids = if role_ids.is_empty() {
                    roles.iter().map(|role| role.id.clone()).collect()
                } else {
                    role_ids
                };
                let permissions = crate::role_model::permissions_from_roles(
                    &roles,
                    &g.menus.values().cloned().collect::<Vec<_>>(),
                );
                let row = UserTenantMembership {
                    user_id,
                    scope: RoleScope::Tenant,
                    tenant_id: Some(tenant_id.clone()),
                    role_ids,
                    dept_id: Some(root_dept_id.clone()),
                    permissions,
                    status: MembershipStatus::Active,
                    created_at_unix_ms: (now as i64).saturating_mul(1000),
                };
                // Preserve an existing membership (operator dept/role edits win).
                g.memberships
                    .entry((
                        row.user_id.clone(),
                        row.scope,
                        row.tenant_id.clone().unwrap_or_default(),
                    ))
                    .or_insert_with(|| row.clone())
                    .clone()
            });

            Ok(ProvisionedTenant {
                tenant,
                roles,
                root_dept_id,
                bootstrap_membership,
            })
        })
    }
}
