use super::*;

impl DictionaryStore for MemoryCatalog {
    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.dict_types.values().cloned().collect();
            v.sort_by(|a, b| a.code.cmp(&b.code));
            Ok(v)
        })
    }
    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .dict_types
                .insert(row.id.clone(), row);
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_dict_type(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").dict_types.remove(&id);
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn list_dict_items(&self, type_code: Option<String>) -> CatalogFuture<'_, Vec<DictItemRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g
                .dict_items
                .values()
                .filter(|i| {
                    type_code
                        .as_deref()
                        .map(|c| i.type_code == c)
                        .unwrap_or(true)
                })
                .cloned()
                .collect();
            v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.label.cmp(&b.label)));
            Ok(v)
        })
    }
    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .dict_items
                .insert(row.id.clone(), row);
            self.invalidate_config_cache();
            Ok(())
        })
    }
    fn delete_dict_item(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").dict_items.remove(&id);
            self.invalidate_config_cache();
            Ok(())
        })
    }
}
