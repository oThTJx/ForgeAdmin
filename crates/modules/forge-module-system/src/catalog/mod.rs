//! System catalog contract + in-memory implementation.
//!
//! The product host uses [`PgCatalog`](crate::PgCatalog) (feature `postgres`);
//! [`MemoryCatalog`] backs examples and unit tests with the same async contract.

use crate::role_model::{DataScope, RoleStatus};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

mod memory_roles;
mod memory_menus;
mod memory_depts;
mod memory_tenants;
mod memory_dicts;
mod memory_config;
mod memory_profiles;
mod memory_login_logs;
mod memory_dashboard;


/// Role v2: authorization is `menu_ids` (nodes grant permissions) plus
/// `data_scope`; derived permission codes are never stored on the role.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoleRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    pub menu_ids: Vec<String>,
    pub remark: Option<String>,
    #[serde(default)]
    pub data_scope: DataScope,
    #[serde(default)]
    pub dept_ids: Vec<String>,
    #[serde(default)]
    pub status: RoleStatus,
    #[serde(default)]
    pub sort: i32,
    #[serde(default)]
    pub builtin: bool,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for RoleRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            menu_ids: Vec::new(),
            remark: None,
            data_scope: DataScope::SelfOnly,
            dept_ids: Vec::new(),
            status: RoleStatus::Active,
            sort: 0,
            builtin: false,
            created_at: 0,
            updated_at: 0,
        }
    }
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
        mut self,
        id: String,
        owner_id: Option<String>,
        admin_edited: bool,
    ) -> MenuRecord {
        if self.menu_type == "button" {
            // Buttons are permission carriers, not navigation: the wire shape
            // defaults `visible` / `keep_alive` / `always_show` to true and lets
            // clients echo presentation fields, so normalize here (before
            // `validate_menu`) instead of rejecting a default-shaped button.
            self.visible = false;
            self.keep_alive = false;
            self.always_show = false;
            self.badge_dot = false;
            self.badge_text = None;
            self.path = None;
            self.component_key = None;
            self.redirect = None;
            self.active_path = None;
            self.link_url = None;
            self.iframe = false;
            self.query_params.clear();
            self.fixed_tab = false;
            self.hide_tab = false;
        }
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

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeptRecord {
    #[serde(default)]
    pub id: String,
    pub parent_id: Option<String>,
    pub name: String,
    pub sort: i32,
    pub status: String,
    /// Owning tenant ([`crate::tenant`]). `None` when the deployment runs with
    /// `FORGE_TENANT_MODE=off` or for rows created before tenant mode was on;
    /// such rows are only addressable in off mode.
    #[serde(default)]
    pub tenant_id: Option<String>,
}

/// Tenant lifecycle state. Disabling blocks new provisioning and existing
/// sessions are revoked by the tenant admin surface; deleting requires no users
/// or departments to reference the tenant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TenantStatus {
    #[default]
    Active,
    Disabled,
}

impl TenantStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
}

/// Durable tenant registry entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TenantRecord {
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub status: TenantStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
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
pub trait RoleStore: Send + Sync {
    fn list_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>>;

    fn get_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>>;

    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()>;

    fn delete_role(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Maintenance grant: give every enabled non-button node to roles that have
    /// no grants yet (`menu_ids = '[]'`, non-`builtin`). Writes `menu_ids` only.
    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64>;

    /// Union of the permission codes carried by the menu nodes granted to
    /// `role_ids` (active roles only; a builtin role yields `*`).
    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>>;

    /// Role ids whose `menu_ids` contain `menu_id` (sorted).
    fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>>;
}

pub trait MenuStore: Send + Sync {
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

    fn sync_menu_seeds(
        &self,
        active_owner_ids: &[String],
        seeds: Vec<MenuRecord>,
    ) -> CatalogFuture<'_, MenuSeedSyncReport>;
}

pub trait DeptStore: Send + Sync {
    fn list_depts(&self) -> CatalogFuture<'_, Vec<DeptRecord>>;

    fn get_dept(&self, id: String) -> CatalogFuture<'_, Option<DeptRecord>>;

    fn save_dept(&self, dept: DeptRecord) -> CatalogFuture<'_, ()>;

    fn delete_dept(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Strip `dept_id` from every role's `dept_ids`, returning the ids of the
    /// roles that changed (sorted).
    ///
    /// `dept_ids` is cleared for **every** data scope (`all` / `dept` /
    /// `dept_and_sub` / `self` / `custom`): the column only carries meaning for
    /// `custom`, so stale ids elsewhere are dead weight. A `custom` role whose
    /// list becomes empty is **deny-all** until an operator re-grants
    /// departments — the scope is never auto-widened (fail-closed). Option order
    /// is preserved (memory: `Vec` retain; PG: `WITH ORDINALITY` +
    /// `jsonb_agg(elem ORDER BY ord)`).
    fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>>;
}

pub trait TenantStore: Send + Sync {
    fn list_tenants(&self) -> CatalogFuture<'_, Vec<TenantRecord>>;

    fn get_tenant(&self, id: String) -> CatalogFuture<'_, Option<TenantRecord>>;

    fn save_tenant(&self, tenant: TenantRecord) -> CatalogFuture<'_, ()>;

    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Register a tenant id when an identity row references it implicitly.
    fn ensure_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            if self.get_tenant(id.clone()).await?.is_none() {
                let now = now_unix_secs();
                let name = if id == forge_kernel::core::SINGLE_TENANT_ID {
                    "Default".to_string()
                } else {
                    id.clone()
                };
                self.save_tenant(TenantRecord {
                    id: id.clone(),
                    name,
                    status: TenantStatus::Active,
                    description: None,
                    created_at: now,
                    updated_at: now,
                })
                .await?;
            }
            Ok(())
        })
    }
}

pub trait DictionaryStore: Send + Sync {
    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>>;

    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()>;

    fn delete_dict_type(&self, id: String) -> CatalogFuture<'_, ()>;

    fn list_dict_items(&self, type_code: Option<String>) -> CatalogFuture<'_, Vec<DictItemRecord>>;

    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()>;

    fn delete_dict_item(&self, id: String) -> CatalogFuture<'_, ()>;
}

pub trait ConfigStore: Send + Sync {
    fn list_params(&self) -> CatalogFuture<'_, Vec<ParamRecord>>;

    fn save_param(&self, row: ParamRecord) -> CatalogFuture<'_, ()>;

    fn delete_param(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Monotonic revision for dict/param cache consumers (process-local).
    fn config_revision(&self) -> u64 {
        0
    }

    /// Bump [`Self::config_revision`] after a dict/param mutation (default no-op).
    fn invalidate_config_cache(&self) {}
}

pub trait UserProfileStore: Send + Sync {
    fn get_user_extra(&self, user_id: String) -> CatalogFuture<'_, UserProfileExtra>;

    fn set_user_extra(&self, user_id: String, extra: UserProfileExtra) -> CatalogFuture<'_, ()>;

    /// All stored extras (user id + roles + dept) — used to refresh dept scopes.
    fn list_user_extras(&self) -> CatalogFuture<'_, Vec<(String, UserProfileExtra)>>;
}

pub trait LoginLogStore: Send + Sync {
    fn append_login_log(&self, log: LoginLogRecord) -> CatalogFuture<'_, ()>;

    fn list_login_logs(&self) -> CatalogFuture<'_, Vec<LoginLogRecord>>;

    /// Paged login logs (newest first) with optional case-insensitive search over
    /// username / message / entry. Default slices [`Self::list_login_logs`];
    /// database backends should push down LIMIT/OFFSET.
    ///
    /// When `tenant_user_ids` is `Some`, only rows whose `user_id` is in that set
    /// are visible (rows without `user_id` stay hidden — fail closed for tenant
    /// operators). Pass `None` for deployment-wide lists (`FORGE_TENANT_MODE=off`).
    fn login_logs_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
        tenant_user_ids: Option<Vec<String>>,
    ) -> CatalogFuture<'_, (Vec<LoginLogRecord>, u64)> {
        Box::pin(async move {
            let all = self.list_login_logs().await?;
            let tenant_set = tenant_user_ids
                .map(|ids| ids.into_iter().collect::<std::collections::HashSet<_>>());
            let filtered: Vec<LoginLogRecord> = all
                .into_iter()
                .filter(|l| match &tenant_set {
                    None => true,
                    Some(set) => l
                        .user_id
                        .as_ref()
                        .map(|id| set.contains(id))
                        .unwrap_or(false),
                })
                .filter(|l| match &query {
                    Some(q) if !q.trim().is_empty() => {
                        let needle = q.to_lowercase();
                        l.username.to_lowercase().contains(&needle)
                            || l.message.to_lowercase().contains(&needle)
                            || l.entry
                                .as_deref()
                                .map(|e| e.to_lowercase().contains(&needle))
                                .unwrap_or(false)
                    }
                    _ => true,
                })
                .collect();
            let total = filtered.len() as u64;
            let items = filtered
                .into_iter()
                .skip(offset as usize)
                .take(limit as usize)
                .collect();
            Ok((items, total))
        })
    }
}

pub trait DashboardStore: Send + Sync {
    /// Aggregate dashboard counters.
    ///
    /// When `tenant_user_ids` is `Some`, login trends / recent logins / role
    /// distribution are restricted to those users. `roles` / `menus` counts stay
    /// deployment-wide (shared configuration). Pass `None` for the full host.
    fn dashboard_stats(
        &self,
        user_count: usize,
        session_count: usize,
        tenant_user_ids: Option<Vec<String>>,
    ) -> CatalogFuture<'_, Value>;
}

/// Aggregate catalog facade over the nine system sub-domain ports.
pub trait CatalogStore:
    RoleStore
    + MenuStore
    + DeptStore
    + TenantStore
    + DictionaryStore
    + ConfigStore
    + UserProfileStore
    + LoginLogStore
    + DashboardStore
{}

#[derive(Default)]
struct Inner {
    roles: HashMap<String, RoleRecord>,
    menus: HashMap<String, MenuRecord>,
    depts: HashMap<String, DeptRecord>,
    tenants: HashMap<String, TenantRecord>,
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

impl CatalogStore for MemoryCatalog {}
