use super::*;

/// Tenant predicate shared by every tenant-scoped role read: the row must live
/// in the tenant domain **and** be owned by that tenant, so a deployment role is
/// never visible through a tenant path.
fn in_tenant(role: &RoleRecord, tenant_id: &str) -> bool {
    role.scope == RoleScope::Tenant && role.tenant_id.as_deref() == Some(tenant_id)
}

impl RoleStore for MemoryCatalog {
    fn list_roles(&self, tenant_id: String) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g
                .roles
                .values()
                .filter(|r| in_tenant(r, &tenant_id))
                .cloned()
                .collect();
            v.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(v)
        })
    }
    fn list_platform_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g
                .roles
                .values()
                .filter(|r| r.scope == RoleScope::Deployment)
                .cloned()
                .collect();
            v.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
            Ok(v)
        })
    }
    fn list_all_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.roles.values().cloned().collect();
            v.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| a.id.cmp(&b.id)));
            Ok(v)
        })
    }
    fn get_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .roles
                .get(&id)
                // A role of another tenant (or of the platform domain) is simply
                // not addressable.
                .filter(|role| in_tenant(role, &tenant_id))
                .cloned())
        })
    }
    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            validate_role_domain(&role)?;
            self.inner
                .lock()
                .expect("poison")
                .roles
                .insert(role.id.clone(), role);
            Ok(())
        })
    }
    fn delete_platform_role(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut guard = self.inner.lock().expect("poison");
            guard.roles.retain(|_key, role| !(role.id == id && role.tenant_id.is_none()));
            Ok(())
        })
    }

    fn delete_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            if g.roles
                .get(&id)
                .is_some_and(|role| in_tenant(role, &tenant_id))
            {
                g.roles.remove(&id);
            }
            Ok(())
        })
    }
    fn grant_all_enabled_menus_to_empty_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            let menus: Vec<crate::catalog::MenuRecord> = g.menus.values().cloned().collect();
            let products = g.products.clone();
            let mut touched = 0u64;
            for role in g.roles.values_mut() {
                let product = role
                    .product_id
                    .as_deref()
                    .and_then(|id| products.get(id));
                let Some(menu_ids) =
                    crate::role_product::maintenance_menus_for_empty_deployment_role(
                        role, product, &menus,
                    )
                else {
                    continue;
                };
                // Maintenance write: grants only, not an operator edit, so the
                // role's `created_at` / `updated_at` stamps stay untouched.
                role.menu_ids = menu_ids;
                touched += 1;
            }
            Ok(touched)
        })
    }
    fn permissions_for_roles(
        &self,
        tenant_id: String,
        role_ids: Vec<String>,
    ) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let roles: Vec<RoleRecord> = role_ids
                .iter()
                .filter_map(|id| g.roles.get(id).cloned())
                .filter(|role| in_tenant(role, &tenant_id))
                .collect();
            let menus: Vec<MenuRecord> = g.menus.values().cloned().collect();
            Ok(crate::role_model::permissions_from_roles(&roles, &menus))
        })
    }
    fn roles_for_menu(&self, tenant_id: String, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut ids: Vec<String> = g
                .roles
                .values()
                .filter(|r| in_tenant(r, &tenant_id))
                .filter(|r| r.menu_ids.iter().any(|m| m == &menu_id))
                .map(|r| r.id.clone())
                .collect();
            ids.sort();
            Ok(ids)
        })
    }
}
