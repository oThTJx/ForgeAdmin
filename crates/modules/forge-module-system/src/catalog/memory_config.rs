use super::*;

impl ConfigStore for MemoryCatalog {
    fn list_params(&self) -> CatalogFuture<'_, Vec<ParamRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.params.values().cloned().collect();
            v.sort_by(|a, b| a.key.cmp(&b.key));
            Ok(v)
        })
    }
    fn save_param(&self, row: ParamRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .params
                .insert(row.id.clone(), row);
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_param(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").params.remove(&id);
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn config_revision(&self) -> u64 {
        self.config_revision.load(Ordering::Relaxed)
    }
    fn invalidate_config_cache(&self) {
        self.config_revision.fetch_add(1, Ordering::Relaxed);
    }
}
