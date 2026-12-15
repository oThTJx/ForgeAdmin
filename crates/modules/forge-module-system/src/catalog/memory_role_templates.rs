use super::*;

impl RoleTemplateStore for MemoryCatalog {
    fn list_role_templates(&self) -> CatalogFuture<'_, Vec<RoleTemplateRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.role_templates.values().cloned().collect();
            v.sort_by(|a, b| a.sort.cmp(&b.sort).then_with(|| a.name.cmp(&b.name)));
            Ok(v)
        })
    }
    fn get_role_template(&self, id: String) -> CatalogFuture<'_, Option<RoleTemplateRecord>> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .role_templates
                .get(&id)
                .cloned())
        })
    }
    fn save_role_template(&self, template: RoleTemplateRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .role_templates
                .insert(template.id.clone(), template);
            Ok(())
        })
    }
    fn delete_role_template(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .role_templates
                .remove(&id);
            Ok(())
        })
    }
}
