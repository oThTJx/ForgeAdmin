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
    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").tenants.remove(&id);
            Ok(())
        })
    }
}
