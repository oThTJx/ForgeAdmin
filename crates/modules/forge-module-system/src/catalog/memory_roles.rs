use super::*;

impl RoleStore for MemoryCatalog {
    fn list_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.roles.values().cloned().collect();
            v.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(v)
        })
    }
    fn get_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").roles.get(&id).cloned()) })
    }
    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .roles
                .insert(role.id.clone(), role);
            Ok(())
        })
    }
    fn delete_role(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").roles.remove(&id);
            Ok(())
        })
    }
    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            let enabled_ids: Vec<String> = g
                .menus
                .values()
                .filter(|m| m.enabled && m.menu_type != "button")
                .map(|m| m.id.clone())
                .collect();
            let mut touched = 0u64;
            for role in g.roles.values_mut() {
                if role.builtin || !role.menu_ids.is_empty() {
                    continue;
                }
                // Maintenance write: grants only, not an operator edit, so the
                // role's `created_at` / `updated_at` stamps stay untouched.
                role.menu_ids = enabled_ids.clone();
                touched += 1;
            }
            Ok(touched)
        })
    }
    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let roles: Vec<RoleRecord> = role_ids
                .iter()
                .filter_map(|id| g.roles.get(id).cloned())
                .collect();
            let menus: Vec<MenuRecord> = g.menus.values().cloned().collect();
            Ok(crate::role_model::permissions_from_roles(&roles, &menus))
        })
    }
    fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut ids: Vec<String> = g
                .roles
                .values()
                .filter(|r| r.menu_ids.iter().any(|m| m == &menu_id))
                .map(|r| r.id.clone())
                .collect();
            ids.sort();
            Ok(ids)
        })
    }
}
