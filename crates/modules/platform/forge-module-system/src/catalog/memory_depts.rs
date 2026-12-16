use super::*;

impl DeptStore for MemoryCatalog {
    fn list_depts(&self) -> CatalogFuture<'_, Vec<DeptRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.depts.values().cloned().collect();
            v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.name.cmp(&b.name)));
            Ok(v)
        })
    }
    fn get_dept(&self, id: String) -> CatalogFuture<'_, Option<DeptRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").depts.get(&id).cloned()) })
    }
    fn save_dept(&self, dept: DeptRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner
                .lock()
                .expect("poison")
                .depts
                .insert(dept.id.clone(), dept);
            Ok(())
        })
    }
    fn delete_dept(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            self.inner.lock().expect("poison").depts.remove(&id);
            Ok(())
        })
    }
    fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            let mut affected = Vec::new();
            for role in g.roles.values_mut() {
                let before = role.dept_ids.len();
                role.dept_ids.retain(|d| d != &dept_id);
                if role.dept_ids.len() != before {
                    affected.push(role.id.clone());
                }
            }
            affected.sort();
            Ok(affected)
        })
    }
}
