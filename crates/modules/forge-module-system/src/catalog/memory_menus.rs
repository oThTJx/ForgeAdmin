use super::*;

impl MenuStore for MemoryCatalog {
    fn list_menus(&self) -> CatalogFuture<'_, Vec<MenuRecord>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut v: Vec<_> = g.menus.values().cloned().collect();
            v.sort_by(|a, b| a.sort.cmp(&b.sort).then(a.id.cmp(&b.id)));
            Ok(v)
        })
    }
    fn get_menu(&self, id: String) -> CatalogFuture<'_, Option<MenuRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").menus.get(&id).cloned()) })
    }
    fn save_menu(&self, mut menu: MenuRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            if let Some(existing) = g.menus.get(&menu.id) {
                menu.owner_id = existing.owner_id.clone();
            }
            menu.admin_edited = true;
            g.menus.insert(menu.id.clone(), menu);
            Ok(())
        })
    }
    fn delete_menu(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.menus.remove(&id);
            for role in g.roles.values_mut() {
                role.menu_ids.retain(|mid| mid != &id);
            }
            Ok(())
        })
    }
    fn upsert_menu_seed(&self, mut menu: MenuRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            menu.admin_edited = false;
            match g.menus.get(&menu.id) {
                Some(existing) if existing.admin_edited => {}
                Some(existing) if existing.owner_id != menu.owner_id => {}
                _ => {
                    g.menus.insert(menu.id.clone(), menu);
                }
            }
            Ok(())
        })
    }
    fn reorder_menus(
        &self,
        parent_id: Option<String>,
        ordered_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            let mut seen = HashSet::new();
            for id in &ordered_ids {
                if !seen.insert(id) {
                    return Err("duplicate menu id in reorder".into());
                }
                let Some(menu) = g.menus.get(id) else {
                    return Err(format!("menu not found: {id}"));
                };
                if menu.parent_id != parent_id {
                    return Err("menu parent mismatch".into());
                }
            }
            let siblings: HashSet<&String> = g
                .menus
                .values()
                .filter(|m| m.parent_id == parent_id)
                .map(|m| &m.id)
                .collect();
            let requested: HashSet<&String> = ordered_ids.iter().collect();
            if siblings != requested {
                return Err("ordered_ids must contain every sibling exactly once".into());
            }
            for (index, id) in ordered_ids.iter().enumerate() {
                if let Some(menu) = g.menus.get_mut(id) {
                    menu.sort = index as i32;
                }
            }
            Ok(())
        })
    }
    fn sync_menu_seeds(
        &self,
        active_owner_ids: &[String],
        seeds: Vec<MenuRecord>,
    ) -> CatalogFuture<'_, MenuSeedSyncReport> {
        let active_owner_ids = active_owner_ids.to_vec();
        Box::pin(async move {
            let active: HashSet<String> = active_owner_ids.into_iter().collect();
            let seed_ids: HashSet<String> = seeds.iter().map(|s| s.id.clone()).collect();
            let mut report = MenuSeedSyncReport::default();
            let mut g = self.inner.lock().expect("poison");

            for mut seed in seeds {
                seed.admin_edited = false;
                match g.menus.get(&seed.id) {
                    Some(existing) if existing.admin_edited => {}
                    Some(existing) if existing.owner_id != seed.owner_id => {}
                    _ => {
                        g.menus.insert(seed.id.clone(), seed);
                        report.upserted += 1;
                    }
                }
            }

            let stale: Vec<String> = g
                .menus
                .values()
                .filter(|m| {
                    let Some(owner) = m.owner_id.as_ref() else {
                        return false;
                    };
                    if !active.contains(owner) {
                        return true;
                    }
                    !seed_ids.contains(&m.id)
                })
                .map(|m| m.id.clone())
                .collect();

            for id in stale {
                g.menus.remove(&id);
                report.deleted += 1;
                for role in g.roles.values_mut() {
                    let before = role.menu_ids.len();
                    role.menu_ids.retain(|mid| mid != &id);
                    if role.menu_ids.len() != before {
                        report.role_links_removed += 1;
                    }
                }
            }
            Ok(report)
        })
    }
}
