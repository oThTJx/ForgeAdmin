use super::*;

impl UserProfileStore for MemoryCatalog {
    fn get_user_extra(&self, user_id: String) -> CatalogFuture<'_, UserProfileExtra> {
        Box::pin(async move {
            Ok(self
                .inner
                .lock()
                .expect("poison")
                .user_extras
                .get(&user_id)
                .cloned()
                .unwrap_or(UserProfileExtra {
                    role_ids: Vec::new(),
                    dept_id: None,
                }))
        })
    }
    fn set_user_extra(&self, user_id: String, extra: UserProfileExtra) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .user_extras
                .insert(user_id, extra);
            Ok(())
        })
    }
    fn list_user_extras(&self) -> CatalogFuture<'_, Vec<(String, UserProfileExtra)>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut rows: Vec<_> = g
                .user_extras
                .iter()
                .map(|(id, extra)| (id.clone(), extra.clone()))
                .collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            Ok(rows)
        })
    }
}
