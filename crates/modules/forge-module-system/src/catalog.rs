//! System catalog contract + in-memory implementation.
//!
//! The product host uses [`PgCatalog`](crate::PgCatalog) (feature `postgres`);
//! [`MemoryCatalog`] backs examples and unit tests with the same async contract.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub permissions: Vec<String>,
    pub menu_ids: Vec<String>,
    pub remark: Option<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuRecord {
    #[serde(default)]
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    /// `dir` | `menu` | `link`
    pub menu_type: String,
    pub path: Option<String>,
    pub component_key: Option<String>,
    pub permission: Option<String>,
    pub icon: Option<String>,
    pub redirect: Option<String>,
    pub active_path: Option<String>,
    pub link_url: Option<String>,
    #[serde(default)]
    pub iframe: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub keep_alive: bool,
    #[serde(default)]
    pub fixed_tab: bool,
    #[serde(default)]
    pub hide_tab: bool,
    #[serde(default = "default_true")]
    pub always_show: bool,
    #[serde(default)]
    pub badge_dot: bool,
    pub badge_text: Option<String>,
    #[serde(default)]
    pub query_params: BTreeMap<String, String>,
    pub description: Option<String>,
    #[serde(default)]
    pub sort: i32,
    pub owner_id: Option<String>,
    /// Internal: admin took ownership; seeds stop overwriting this id.
    #[serde(skip)]
    pub admin_edited: bool,
}

impl Default for MenuRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            parent_id: None,
            title: String::new(),
            title_i18n: BTreeMap::new(),
            menu_type: "menu".into(),
            path: None,
            component_key: None,
            permission: None,
            icon: None,
            redirect: None,
            active_path: None,
            link_url: None,
            iframe: false,
            enabled: true,
            visible: true,
            keep_alive: true,
            fixed_tab: false,
            hide_tab: false,
            always_show: true,
            badge_dot: false,
            badge_text: None,
            query_params: BTreeMap::new(),
            description: None,
            sort: 0,
            owner_id: None,
            admin_edited: false,
        }
    }
}

/// Write boundary: no id / owner_id / admin_edited.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MenuWrite {
    pub parent_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub title_i18n: BTreeMap<String, String>,
    pub menu_type: String,
    pub path: Option<String>,
    pub component_key: Option<String>,
    pub permission: Option<String>,
    pub icon: Option<String>,
    pub redirect: Option<String>,
    pub active_path: Option<String>,
    pub link_url: Option<String>,
    #[serde(default)]
    pub iframe: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub keep_alive: bool,
    #[serde(default)]
    pub fixed_tab: bool,
    #[serde(default)]
    pub hide_tab: bool,
    #[serde(default = "default_true")]
    pub always_show: bool,
    #[serde(default)]
    pub badge_dot: bool,
    pub badge_text: Option<String>,
    #[serde(default)]
    pub query_params: BTreeMap<String, String>,
    pub description: Option<String>,
    #[serde(default)]
    pub sort: i32,
}

impl MenuWrite {
    pub fn into_record(
        self,
        id: String,
        owner_id: Option<String>,
        admin_edited: bool,
    ) -> MenuRecord {
        MenuRecord {
            id,
            parent_id: self.parent_id,
            title: self.title,
            title_i18n: self.title_i18n,
            menu_type: self.menu_type,
            path: self.path,
            component_key: self.component_key,
            permission: self.permission,
            icon: self.icon,
            redirect: self.redirect,
            active_path: self.active_path,
            link_url: self.link_url,
            iframe: self.iframe,
            enabled: self.enabled,
            visible: self.visible,
            keep_alive: self.keep_alive,
            fixed_tab: self.fixed_tab,
            hide_tab: self.hide_tab,
            always_show: self.always_show,
            badge_dot: self.badge_dot,
            badge_text: self.badge_text,
            query_params: self.query_params,
            description: self.description,
            sort: self.sort,
            owner_id,
            admin_edited,
        }
    }
}

impl MenuRecord {
    pub fn into_write(&self) -> MenuWrite {
        MenuWrite {
            parent_id: self.parent_id.clone(),
            title: self.title.clone(),
            title_i18n: self.title_i18n.clone(),
            menu_type: self.menu_type.clone(),
            path: self.path.clone(),
            component_key: self.component_key.clone(),
            permission: self.permission.clone(),
            icon: self.icon.clone(),
            redirect: self.redirect.clone(),
            active_path: self.active_path.clone(),
            link_url: self.link_url.clone(),
            iframe: self.iframe,
            enabled: self.enabled,
            visible: self.visible,
            keep_alive: self.keep_alive,
            fixed_tab: self.fixed_tab,
            hide_tab: self.hide_tab,
            always_show: self.always_show,
            badge_dot: self.badge_dot,
            badge_text: self.badge_text.clone(),
            query_params: self.query_params.clone(),
            description: self.description.clone(),
            sort: self.sort,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeptRecord {
    #[serde(default)]
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i32,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictTypeRecord {
    #[serde(default)]
    pub id: String,
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DictItemRecord {
    #[serde(default)]
    pub id: String,
    pub type_code: String,
    pub label: String,
    #[serde(default)]
    pub label_i18n: BTreeMap<String, String>,
    pub value: String,
    pub sort: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ParamRecord {
    #[serde(default)]
    pub id: String,
    pub key: String,
    pub value: String,
    pub remark: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoginLogRecord {
    #[serde(default)]
    pub id: String,
    pub username: String,
    pub user_id: Option<String>,
    pub success: bool,
    pub message: String,
    pub at_unix: u64,
    pub entry: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserProfileExtra {
    pub role_ids: Vec<String>,
    pub dept_id: Option<String>,
}

pub type CatalogResult<T> = Result<T, String>;
pub type CatalogFuture<'a, T> = Pin<Box<dyn Future<Output = CatalogResult<T>> + Send + 'a>>;

#[derive(Debug, Clone, Default)]
pub struct MenuSeedSyncReport {
    pub upserted: u64,
    pub deleted: u64,
    pub role_links_removed: u64,
}

/// Persistence contract for roles / menus / org / dicts / params / login logs /
/// user extras. Async so a database backend fits; implementations decide storage.
pub trait CatalogStore: Send + Sync {
    fn list_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>>;
    fn get_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>>;
    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()>;
    fn delete_role(&self, id: String) -> CatalogFuture<'_, ()>;

    fn list_menus(&self) -> CatalogFuture<'_, Vec<MenuRecord>>;
    fn get_menu(&self, id: String) -> CatalogFuture<'_, Option<MenuRecord>>;
    fn save_menu(&self, menu: MenuRecord) -> CatalogFuture<'_, ()>;
    /// Delete menu and strip id from all role `menu_ids` (atomic).
    fn delete_menu(&self, id: String) -> CatalogFuture<'_, ()>;
    /// Seed insert/update when `admin_edited` is false (same owner).
    fn upsert_menu_seed(&self, menu: MenuRecord) -> CatalogFuture<'_, ()>;
    fn reorder_menus(
        &self,
        parent_id: Option<String>,
        ordered_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()>;
    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64>;
    fn sync_menu_seeds(
        &self,
        active_owner_ids: &[String],
        seeds: Vec<MenuRecord>,
    ) -> CatalogFuture<'_, MenuSeedSyncReport>;

    fn list_depts(&self) -> CatalogFuture<'_, Vec<DeptRecord>>;
    fn get_dept(&self, id: String) -> CatalogFuture<'_, Option<DeptRecord>>;
    fn save_dept(&self, dept: DeptRecord) -> CatalogFuture<'_, ()>;
    fn delete_dept(&self, id: String) -> CatalogFuture<'_, ()>;

    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>>;
    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()>;
    fn delete_dict_type(&self, id: String) -> CatalogFuture<'_, ()>;

    fn list_dict_items(&self, type_code: Option<String>) -> CatalogFuture<'_, Vec<DictItemRecord>>;
    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()>;
    fn delete_dict_item(&self, id: String) -> CatalogFuture<'_, ()>;

    fn list_params(&self) -> CatalogFuture<'_, Vec<ParamRecord>>;
    fn save_param(&self, row: ParamRecord) -> CatalogFuture<'_, ()>;
    fn delete_param(&self, id: String) -> CatalogFuture<'_, ()>;

    fn append_login_log(&self, log: LoginLogRecord) -> CatalogFuture<'_, ()>;
    fn list_login_logs(&self) -> CatalogFuture<'_, Vec<LoginLogRecord>>;

    /// Paged login logs (newest first) with optional case-insensitive search over
    /// username / message / entry. Default slices [`Self::list_login_logs`];
    /// database backends should push down LIMIT/OFFSET.
    fn login_logs_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
    ) -> CatalogFuture<'_, (Vec<LoginLogRecord>, u64)> {
        Box::pin(async move {
            let all = self.list_login_logs().await?;
            let filtered: Vec<LoginLogRecord> = match query {
                Some(q) if !q.trim().is_empty() => {
                    let needle = q.to_lowercase();
                    all.into_iter()
                        .filter(|l| {
                            l.username.to_lowercase().contains(&needle)
                                || l.message.to_lowercase().contains(&needle)
                                || l.entry
                                    .as_deref()
                                    .map(|e| e.to_lowercase().contains(&needle))
                                    .unwrap_or(false)
                        })
                        .collect()
                }
                _ => all,
            };
            let total = filtered.len() as u64;
            let items = filtered
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            Ok((items, total))
        })
    }

    fn get_user_extra(&self, user_id: String) -> CatalogFuture<'_, UserProfileExtra>;
    fn set_user_extra(&self, user_id: String, extra: UserProfileExtra) -> CatalogFuture<'_, ()>;
    /// All stored extras (user id + roles + dept) — used to refresh dept scopes.
    fn list_user_extras(&self) -> CatalogFuture<'_, Vec<(String, UserProfileExtra)>>;

    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>>;
    fn dashboard_stats(&self, user_count: usize, session_count: usize) -> CatalogFuture<'_, Value>;

    /// Monotonic revision for dict/param cache consumers (process-local).
    fn config_revision(&self) -> u64 {
        0
    }

    /// Bump [`Self::config_revision`] after a dict/param mutation (default no-op).
    fn invalidate_config_cache(&self) {}
}

#[derive(Default)]
struct Inner {
    roles: HashMap<String, RoleRecord>,
    menus: HashMap<String, MenuRecord>,
    depts: HashMap<String, DeptRecord>,
    dict_types: HashMap<String, DictTypeRecord>,
    dict_items: HashMap<String, DictItemRecord>,
    params: HashMap<String, ParamRecord>,
    login_logs: Vec<LoginLogRecord>,
    user_extras: HashMap<String, UserProfileExtra>,
}

/// In-process catalog for examples and unit tests (not durable).
#[derive(Clone, Default)]
pub struct MemoryCatalog {
    inner: Arc<Mutex<Inner>>,
    config_revision: Arc<AtomicU64>,
}

impl MemoryCatalog {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }
}

impl CatalogStore for MemoryCatalog {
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

    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            let enabled_ids: Vec<String> = g
                .menus
                .values()
                .filter(|m| m.enabled)
                .map(|m| m.id.clone())
                .collect();
            let mut touched = 0u64;
            for role in g.roles.values_mut() {
                let is_wild = role.permissions.iter().any(|p| p == "*");
                if is_wild || !role.menu_ids.is_empty() {
                    continue;
                }
                role.menu_ids = enabled_ids.clone();
                touched += 1;
            }
            Ok(touched)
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

    fn append_login_log(&self, log: LoginLogRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut g = self.inner.lock().expect("poison");
            g.login_logs.insert(0, log);
            if g.login_logs.len() > 2000 {
                g.login_logs.truncate(2000);
            }
            Ok(())
        })
    }

    fn list_login_logs(&self) -> CatalogFuture<'_, Vec<LoginLogRecord>> {
        Box::pin(async move { Ok(self.inner.lock().expect("poison").login_logs.clone()) })
    }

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

    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let mut set = Vec::new();
            for id in &role_ids {
                if let Some(role) = g.roles.get(id) {
                    for p in &role.permissions {
                        if !set.iter().any(|x| x == p) {
                            set.push(p.clone());
                        }
                    }
                }
            }
            Ok(set)
        })
    }

    fn dashboard_stats(&self, user_count: usize, session_count: usize) -> CatalogFuture<'_, Value> {
        Box::pin(async move {
            let g = self.inner.lock().expect("poison");
            let today = forge_auth::unix_now() / 86_400;
            let login_today = g
                .login_logs
                .iter()
                .filter(|l| l.success && l.at_unix / 86_400 == today)
                .count();
            let mut role_counts: BTreeMap<String, (String, usize)> = BTreeMap::new();
            for extra in g.user_extras.values() {
                for role_id in &extra.role_ids {
                    if let Some(role) = g.roles.get(role_id) {
                        role_counts
                            .entry(role_id.clone())
                            .or_insert_with(|| (role.name.clone(), 0))
                            .1 += 1;
                    }
                }
            }
            let mut role_distribution: Vec<_> = role_counts
                .into_iter()
                .map(|(id, (name, value))| json!({ "id": id, "name": name, "value": value }))
                .collect();
            role_distribution.sort_by(|a, b| {
                b["value"]
                    .as_u64()
                    .cmp(&a["value"].as_u64())
                    .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
            });
            let login_trend: Vec<Value> = (0..7)
                .map(|offset| {
                    let day_unix = today.saturating_sub(6 - offset);
                    let (success, failed) = g
                        .login_logs
                        .iter()
                        .filter(|log| log.at_unix / 86_400 == day_unix)
                        .fold((0usize, 0usize), |(success, failed), log| {
                            if log.success {
                                (success + 1, failed)
                            } else {
                                (success, failed + 1)
                            }
                        });
                    json!({
                        "day_unix": day_unix,
                        "success": success,
                        "failed": failed,
                    })
                })
                .collect();
            let mut recent_logins = g.login_logs.clone();
            recent_logins.sort_by_key(|log| std::cmp::Reverse(log.at_unix));
            recent_logins.truncate(8);
            Ok(serde_json::json!({
                "users": user_count,
                "roles": g.roles.len(),
                "menus": g.menus.len(),
                "sessions": session_count,
                "login_today": login_today,
                "login_logs": g.login_logs.len(),
                "login_trend": login_trend,
                "role_distribution": role_distribution,
                "recent_logins": recent_logins,
            }))
        })
    }
}
