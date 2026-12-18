//! System catalog contract + in-memory implementation.
//!
//! The product host uses [`PgCatalog`](crate::PgCatalog) (feature `postgres`);
//! [`MemoryCatalog`] backs examples and unit tests with the same async contract.

use crate::role_model::{DataScope, RoleStatus};
use forge_admin_runtime::MenuSurface;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

mod memory_products;
mod product_store;
mod membership;
mod memory_config;
mod memory_dashboard;
mod memory_depts;
mod memory_dicts;
mod memory_login_logs;
mod memory_menus;
mod memory_roles;
mod memory_tenants;

pub use product_store::ProductStore;
pub use membership::{
    active_membership, active_membership_at, ensure_platform_assignment_allowed,
    ensure_tenant_assignment_allowed, TENANT_MEMBERSHIP_REQUIRES_TENANT_USER,
    validate_membership_domain,
    MembershipStatus, MembershipStore, MemoryMembershipStore, UserTenantMembership,
    PLATFORM_ROLE_REQUIRES_PLATFORM_USER,
};

/// Identity domain of a role or membership row (`forge_roles.scope` /
/// `forge_user_tenants.scope`).
///
/// A user lives in exactly one domain (design §3.1): it holds tenant
/// memberships (`tenant`), or it is a platform user with `deployment` rows and
/// no tenant. Rows written before the split carry no `scope` and default to
/// [`RoleScope::Tenant`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum RoleScope {
    /// No tenant: platform-wide roles / memberships.
    Deployment,
    /// Owned by one real tenant (the default domain).
    #[default]
    Tenant,
}

impl RoleScope {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Deployment => "deployment",
            Self::Tenant => "tenant",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "deployment" => Some(Self::Deployment),
            "tenant" => Some(Self::Tenant),
            _ => None,
        }
    }

    /// Read-side parsing fails closed to the tenant domain: an unrecognised
    /// value can never widen a row into the deployment domain.
    pub fn parse_or_tenant(raw: &str) -> Self {
        Self::parse(raw).unwrap_or(Self::Tenant)
    }
}

/// Role v2: authorization is `menu_ids` (nodes grant permissions) plus
/// `data_scope`; derived permission codes are never stored on the role.
///
/// ADR-031 §5 / design §6: a role carries an identity domain. A **tenant** role
/// is owned by a real tenant (`tenant_id` is `Some`, never empty) and is either
/// derived from a product (`system`) or operator-authored inside one product; a
/// tenant create issues no role row. A **deployment** role has no tenant and is
/// invisible to every tenant-scoped read; platform root authority is the
/// `is_super_admin` flag only — no role row grants the wildcard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleRecord {
    #[serde(default)]
    pub id: String,
    /// Identity domain of the row (`Tenant` when omitted on deserialize).
    #[serde(default)]
    pub scope: RoleScope,
    /// Owning tenant: `Some(real id)` for a tenant role, `None` for a
    /// deployment role. Server-owned on write: a console payload omits it and
    /// the handler stamps the addressed domain.
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// Server-managed role flag (built-in Owner / seeded templates); not user-authored.
    #[serde(default)]
    pub system: bool,
    pub name: String,
    pub menu_ids: Vec<String>,
    /// Stable permission codes the role grants (dual-written with `menu_ids`
    /// during the menu-projection migration, W7-1).
    #[serde(default)]
    pub permission_codes: Vec<String>,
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
    pub created_at: u64,
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for RoleRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            scope: RoleScope::Tenant,
            tenant_id: None,
            system: false,
            name: String::new(),
            menu_ids: Vec::new(),
            permission_codes: Vec::new(),
            remark: None,
            data_scope: DataScope::SelfOnly,
            dept_ids: Vec::new(),
            status: RoleStatus::Active,
            sort: 0,
            created_at: 0,
            updated_at: 0,
        }
    }
}

/// Write invariant of one role row's domain columns.
///
/// - tenant: `tenant_id` must be a real (non-empty) id;
/// - deployment: no tenant (the platform domain has exactly one root, the
///   `is_super_admin` flag, design §6).
///

pub fn validate_role_domain(role: &RoleRecord) -> CatalogResult<()> {
    match role.scope {
        RoleScope::Tenant => {
            if role
                .tenant_id
                .as_deref()
                .map(str::trim)
                .unwrap_or_default()
                .is_empty()
            {
                return Err("role.tenant.required".into());
            }
        }
        RoleScope::Deployment => {
            if role
                .tenant_id
                .as_deref()
                .is_some_and(|tenant| !tenant.trim().is_empty())
            {
                return Err("role.scope.tenant_forbidden".into());
            }
        }
    }
    Ok(())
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
    #[serde(default)]
    pub surface: MenuSurface,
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
            surface: MenuSurface::Control,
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
    pub surface: Option<String>,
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
    pub fn require_surface(&self) -> Result<MenuSurface, &'static str> {
        let raw = self.surface.as_deref().ok_or("menu.surface.required")?;
        MenuSurface::parse(raw).ok_or("menu.surface.invalid")
    }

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
            surface: self
                .surface
                .as_deref()
                .and_then(MenuSurface::parse)
                .unwrap_or(MenuSurface::Control),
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
            surface: Some(self.surface.as_str().to_string()),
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

pub(crate) fn now_unix_secs() -> u64 {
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
    #[serde(default)]
    pub data_scope: RoleScope,
    /// Owning tenant. Product paths always stamp a real id (single mode uses
    /// `default`). `None` is invalid for PG (`NOT NULL`) and invisible to
    /// tenant-scoped reads in memory fixtures.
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
    /// Temporary block (billing/holds): rows kept, login denied.
    Suspended,
    /// Retention window before purge: rows kept, login denied, purge only after
    /// the window (`tenant_lifecycle::can_purge`).
    PendingDeletion,
}

impl TenantStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::Suspended => "suspended",
            Self::PendingDeletion => "pending_deletion",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            "suspended" => Some(Self::Suspended),
            "pending_deletion" => Some(Self::PendingDeletion),
            _ => None,
        }
    }
}

/// Lifecycle state of an installed tenant-product instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TenantProductStatus {
    #[default]
    Active,
    Disabled,
    Uninstalled,
}

impl TenantProductStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Disabled => "disabled",
            Self::Uninstalled => "uninstalled",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "active" => Some(Self::Active),
            "disabled" => Some(Self::Disabled),
            "uninstalled" => Some(Self::Uninstalled),
            _ => None,
        }
    }
}

/// Stable tenant product instance (`tenant_product_id`): the ownership key for
/// product-scoped configuration, business data, jobs and events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TenantProductInstance {
    pub id: String,
    pub tenant_id: String,
    /// Product catalog (ProductEdition) id.
    pub product_id: String,
    #[serde(default)]
    pub status: TenantProductStatus,
    #[serde(default)]
    pub assigned_at_unix_ms: i64,
    #[serde(default)]
    pub updated_at_unix_ms: i64,
}

/// Deterministic stable instance id for a `(tenant, product)` pair. Reinstalling
/// a soft-uninstalled product reuses the same id and therefore its data/config.
pub fn tenant_product_instance_id(tenant_id: &str, product_id: &str) -> String {
    format!("{tenant_id}:{product_id}")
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DictTypeRecord {
    #[serde(default)]
    pub id: String,
    pub code: String,
    pub name: String,
    #[serde(default)]
    pub data_scope: RoleScope,
    #[serde(default)]
    pub tenant_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DictItemRecord {
    #[serde(default)]
    pub id: String,
    pub type_code: String,
    pub label: String,
    #[serde(default)]
    pub label_i18n: BTreeMap<String, String>,
    pub value: String,
    pub sort: i32,
    #[serde(default)]
    pub data_scope: RoleScope,
    #[serde(default)]
    pub tenant_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LoginLogRecord {
    #[serde(default)]
    pub id: String,
    pub username: String,
    pub user_id: Option<String>,
    pub success: bool,
    pub message: String,
    pub at_unix: u64,
    pub entry: Option<String>,
    #[serde(default)]
    pub data_scope: RoleScope,
    #[serde(default)]
    pub tenant_id: Option<String>,
}

pub type CatalogResult<T> = Result<T, String>;
pub type CatalogFuture<'a, T> = Pin<Box<dyn Future<Output = CatalogResult<T>> + Send + 'a>>;

#[derive(Debug, Clone, Default)]
pub struct MenuSeedSyncReport {
    pub upserted: u64,
    pub deleted: u64,
    pub role_links_removed: u64,
}

/// Persistence contract for roles / menus / org / dicts / login logs /
/// memberships. Async so a database backend fits; implementations decide storage.
pub trait RoleStore: Send + Sync {
    /// Tenant roles owned by `tenant_id` (the store path for every tenant-scoped
    /// read). Deployment-domain roles are never returned here.
    fn list_roles(&self, tenant_id: String) -> CatalogFuture<'_, Vec<RoleRecord>>;

    /// Deployment-domain roles (no tenant): the platform domain's role set.
    fn list_platform_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>>;

    /// Deployment-wide scan for platform maintenance (role/menu propagation and
    /// super-admin guards). Not an operator listing path.
    fn list_all_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>>;

    fn get_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, Option<RoleRecord>>;

    /// Deployment-scope role lookup (platform domain).
    fn get_platform_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move {
            Ok(self
                .list_platform_roles()
                .await?
                .into_iter()
                .find(|role| role.id == id))
        })
    }

    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()>;

    fn delete_role(&self, tenant_id: String, id: String) -> CatalogFuture<'_, ()>;

    /// Delete a deployment-scope role (tenant_id IS NULL).
    fn delete_platform_role(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Maintenance grant for empty **deployment business** roles that already
    /// name a product (`menu_ids = '[]'`).
    ///
    /// Seeded deployment-role maintenance helpers.
    /// Skips `system` roles (owned by product sync), tenant roles, roles without
    /// Union of the permission codes carried by the menu nodes granted to
    /// `role_ids` (active roles **of `tenant_id`** only). Role ids of another
    /// tenant are ignored (fail closed); no role row yields the wildcard.
    fn permissions_for_roles(
        &self,
        tenant_id: String,
        role_ids: Vec<String>,
    ) -> CatalogFuture<'_, Vec<String>>;

    /// Role ids of `tenant_id` whose `menu_ids` contain `menu_id` (sorted).
    fn roles_for_menu(&self, tenant_id: String, menu_id: String) -> CatalogFuture<'_, Vec<String>>;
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

/// Result of one atomic tenant-create transaction.
#[derive(Debug, Clone, Serialize)]
pub struct ProvisionedTenant {
    pub tenant: TenantRecord,
    pub root_dept_id: String,
    /// First tenant-administrator membership, when a bootstrap user was named.
    pub bootstrap_membership: Option<UserTenantMembership>,
}

pub trait TenantStore: Send + Sync {
    fn list_tenants(&self) -> CatalogFuture<'_, Vec<TenantRecord>>;

    fn get_tenant(&self, id: String) -> CatalogFuture<'_, Option<TenantRecord>>;

    fn save_tenant(&self, tenant: TenantRecord) -> CatalogFuture<'_, ()>;

    /// Active product catalog ids assigned to the tenant.
    fn list_tenant_products(&self, tenant_id: String) -> CatalogFuture<'_, Vec<String>>;

    /// Active `(tenant_id, product_id)` assignments across all tenants.
    fn list_all_tenant_products(&self) -> CatalogFuture<'_, Vec<(String, String)>>;

    /// Every product instance of the tenant (including disabled/uninstalled).
    fn list_tenant_product_instances(
        &self,
        tenant_id: String,
    ) -> CatalogFuture<'_, Vec<TenantProductInstance>>;

    /// Instance of a `(tenant, product)` pair regardless of lifecycle status.
    fn get_tenant_product_instance(
        &self,
        tenant_id: String,
        product_id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>>;

    fn get_tenant_product_instance_by_id(
        &self,
        id: String,
    ) -> CatalogFuture<'_, Option<TenantProductInstance>>;

    /// Atomically save `tenant` and reconcile its product instances. Existing
    /// rows keep their stable id; removed products become `uninstalled` and
    /// re-assignment reactivates the same instance.
    ///
    /// Session invalidation after the change is the caller's
    /// [`crate::EntitlementSync`] concern: the rows written here carry no
    /// authorization of their own.
    fn update_tenant_with_products(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()>;

    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()>;

    /// Entitlement snapshots of every product instance the tenant ever had.
    ///
    /// Default empty: stores that do not persist entitlements simply archive
    /// none, and the caller reports the count instead of guessing.
    fn list_entitlements_for_tenant(
        &self,
        _tenant_id: String,
    ) -> CatalogFuture<'_, Vec<crate::entitlement::EntitlementSnapshot>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// One transaction: tenant row + product assignments + root department +
    /// (optionally) the first tenant membership, which starts with no role id —
    /// the tenant administrator is the built-in Owner role.
    ///
    /// Provisioning issues **no** role template rows: a tenant's roles come from
    /// in-product business roles and the built-in Owner role.
    fn provision_tenant(
        &self,
        tenant: TenantRecord,
        product_ids: Vec<String>,
        bootstrap_user: Option<String>,
    ) -> CatalogFuture<'_, ProvisionedTenant>;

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
    /// Monotonic revision for dict cache consumers (process-local).
    fn config_revision(&self) -> u64 {
        0
    }

    /// Bump [`Self::config_revision`] after a dict mutation (default no-op).
    fn invalidate_config_cache(&self) {}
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
    /// operators). Pass `None` for deployment-wide lists (`FORGE_TENANT_MODE=single`
    /// with no tenant filter, or platform-wide queries).
    fn login_logs_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
        scope: Option<(RoleScope, Option<String>)>,
    ) -> CatalogFuture<'_, (Vec<LoginLogRecord>, u64)> {
        Box::pin(async move {
            let all = self.list_login_logs().await?;
            let filtered: Vec<LoginLogRecord> = all
                .into_iter()
                .filter(|l| match &scope {
                    None => true,
                    Some((RoleScope::Deployment, _)) => l.data_scope == RoleScope::Deployment,
                    Some((RoleScope::Tenant, tenant)) => {
                        l.data_scope == RoleScope::Tenant
                            && l.tenant_id.as_deref() == tenant.as_deref()
                    }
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

/// Aggregate catalog facade over the system sub-domain ports.
pub trait CatalogStore:
    RoleStore
    + MenuStore
    + DeptStore
    + TenantStore
    + ProductStore
    + DictionaryStore
    + ConfigStore
    + LoginLogStore
    + DashboardStore
    + MembershipStore
{
}

#[derive(Default)]
struct Inner {
    roles: HashMap<String, RoleRecord>,
    menus: HashMap<String, MenuRecord>,
    depts: HashMap<String, DeptRecord>,
    tenants: HashMap<String, TenantRecord>,
    tenant_product_instances: Vec<TenantProductInstance>,
    dict_types: HashMap<String, DictTypeRecord>,
    dict_items: HashMap<String, DictItemRecord>,
    login_logs: Vec<LoginLogRecord>,
    memberships: membership::MembershipMap,
    products: std::collections::BTreeMap<String, crate::product_catalog::Product>,
    product_version: u64,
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
