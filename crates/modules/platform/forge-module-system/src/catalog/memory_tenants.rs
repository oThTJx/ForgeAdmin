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
                .tenant_product_instances
                .iter()
                .filter(|row| {
                    row.tenant_id == tenant_id && row.status == TenantProductStatus::Active
                })
                .map(|row| row.product_id.clone())
                .collect();
            ids.sort();
            Ok(ids)
        })
    }
    fn list_all_tenant_products(&self) -> CatalogFuture<'_, Vec<(String, String)>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut rows: Vec<(String, String)> = g
                .tenant_product_instances
                .iter()
                .filter(|row| row.status == TenantProductStatus::Active)
                .map(|row| (row.tenant_id.clone(), row.product_id.clone()))
                .collect();
            rows.sort();
            Ok(rows)
        })
    }
    fn list_tenant_product_instances(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<TenantProductInstance>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut rows: Vec<TenantProductInstance> = g
                .tenant_product_instances
                .iter()
                .filter(|row| row.tenant_id == tenant_id)
                .cloned()
                .collect();
            rows.sort_by(|a, b| a.product_id.cmp(&b.product_id));
            Ok(rows)
        })
    }
    fn get_tenant_product_instance(
        &self,
        tenant_id: String,
        product_id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            Ok(g.tenant_product_instances
                .iter()
                .find(|row| row.tenant_id == tenant_id && row.product_id == product_id)
                .cloned())
        })
    }
    fn get_tenant_product_instance_by_id(
        &self,
        id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            Ok(g.tenant_product_instances
                .iter()
                .find(|row| row.id == id)
                .cloned())
        })
    }
    fn update_tenant_with_products(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.tenants.insert(tenant.id.clone(), tenant.clone());
            reconcile_memory_instances(
                &mut g.tenant_product_instances,
                &tenant.id,
                &product_ids,
                (now_unix_secs() as i64).saturating_mul(1000),
            );
            Ok(())
        })
    }
    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.tenants.remove(&id);
            g.tenant_product_instances
                .retain(|row| row.tenant_id != id);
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
            // One lock: the tenant row, its products, the root department and
            // the bootstrap membership land together or not at all. No role row
            // is issued: the built-in Owner role and in-product business roles carry
            // the tenant's authority.
            let mut g = self.inner.lock().expect("poison");
            let tenant_id = tenant.id.clone();
            let now = now_unix_secs();
            g.tenants.insert(tenant_id.clone(), tenant.clone());
            reconcile_memory_instances(
                &mut g.tenant_product_instances,
                &tenant_id,
                &product_ids,
                (now as i64).saturating_mul(1000),
            );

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
                data_scope: RoleScope::Tenant,
                tenant_id: Some(tenant_id.clone()),
            });

            // The bootstrap administrator starts with no role and no grant and
            // stays role-less here: its authority is the product-derived tenant
            // system role, which the tenant role sync derives but never attaches
            // — binding it to a membership is tenant-access wiring.
            let bootstrap_membership = bootstrap_user.map(|user_id| {
                let row = UserTenantMembership {
                    user_id,
                    scope: RoleScope::Tenant,
                    tenant_id: Some(tenant_id.clone()),
                    role_ids: Vec::new(),
                    dept_id: Some(root_dept_id.clone()),
                    permissions: Vec::new(),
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
                root_dept_id,
                bootstrap_membership,
            })
        })
    }
}

fn reconcile_memory_instances(
    rows: &mut Vec<TenantProductInstance>,
    tenant_id: &str,
    product_ids: &[String],
    now_ms: i64,
) {
    for row in rows.iter_mut() {
        if row.tenant_id == tenant_id
            && !product_ids.iter().any(|id| id == &row.product_id)
            && row.status != TenantProductStatus::Uninstalled
        {
            row.status = TenantProductStatus::Uninstalled;
            row.updated_at_unix_ms = now_ms;
        }
    }
    for product_id in product_ids {
        if let Some(row) = rows
            .iter_mut()
            .find(|row| row.tenant_id == tenant_id && row.product_id == *product_id)
        {
            row.status = TenantProductStatus::Active;
            row.updated_at_unix_ms = now_ms;
        } else {
            rows.push(TenantProductInstance {
                id: tenant_product_instance_id(tenant_id, product_id),
                tenant_id: tenant_id.to_string(),
                product_id: product_id.clone(),
                status: TenantProductStatus::Active,
                assigned_at_unix_ms: now_ms,
                updated_at_unix_ms: now_ms,
            });
        }
    }
}
