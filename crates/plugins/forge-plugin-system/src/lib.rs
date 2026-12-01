//! System plugin: auth + org + menus + dicts + params + sessions + audit.

mod captcha;
mod catalog;
pub mod dept_scope;
mod notifications;
mod paging;
mod routes;
mod sys_monitor;

#[cfg(feature = "postgres")]
mod pg_catalog;

#[cfg(feature = "postgres")]
mod idempotency_pg;

#[cfg(feature = "postgres")]
pub use idempotency_pg::{PgIdempotencyStore, SCHEMA_SQL as PG_IDEMPOTENCY_SCHEMA_SQL};

pub use captcha::{
    new_challenge, CaptchaChallenge, CaptchaSettings, CaptchaStore, MemoryCaptchaStore,
    CAPTCHA_TTL_SECS,
};

#[cfg(feature = "postgres")]
pub use captcha::{PgCaptchaStore, PG_CAPTCHA_SCHEMA_SQL};

#[cfg(feature = "redis")]
pub use captcha::RedisCaptchaStore;

pub use notifications::{MemoryNotificationStore, NotificationRecord, NotificationStore};

#[cfg(feature = "postgres")]
pub use notifications::{PgNotificationStore, PG_NOTIFICATIONS_SCHEMA_SQL};

pub use catalog::{
    CatalogFuture, CatalogResult, CatalogStore, DeptRecord, DictItemRecord, DictTypeRecord,
    LoginLogRecord, MemoryCatalog, MenuRecord, ParamRecord, RoleRecord, UserProfileExtra,
};

#[cfg(feature = "postgres")]
pub use pg_catalog::{PgCatalog, SCHEMA_SQL as PG_CATALOG_SCHEMA_SQL};
pub use routes::{
    protected_routes, public_routes, SharedCaptchas, SharedCatalog, SharedHasher,
    SharedInvalidation, SharedNotifications, SharedSessions, SharedUsers,
};

use forge_admin_runtime::ResourceDefinition;
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult,
    ModuleShutdownContext,
};
use forge_plugin_api::{
    merge_admin_bag, ContributionDescriptor, ContributionKind, MenuSeed, PluginManifest,
    PluginModule,
};

pub use forge_plugin_api::i18n_map;
use std::future::Future;
use std::pin::Pin;

pub const PLUGIN_ID: &str = "forge.plugin.system";

pub fn system_permission_codes() -> Vec<&'static str> {
    vec![
        "*",
        "system.user.access",
        "system.user.create",
        "system.user.update",
        "system.user.delete",
        "system.role.access",
        "system.role.update",
        "system.role.delete",
        "system.menu.access",
        "system.menu.update",
        "system.menu.delete",
        "system.dept.access",
        "system.dept.update",
        "system.dept.delete",
        "system.dict.access",
        "system.dict.update",
        "system.dict.delete",
        "system.param.access",
        "system.param.update",
        "system.param.delete",
        "system.login_log.access",
        "system.session.access",
        "system.session.kick",
        "system.monitor.access",
        "audit.read",
    ]
}

pub fn default_menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "dashboard".into(),
            parent_id: None,
            title: "工作台".into(),
            title_i18n: i18n_map("工作台", "Dashboard"),
            // Avoid path "/" which confuses client routers / active keys.
            path: Some("/dashboard".into()),
            component_key: Some("dashboard".into()),
            permission: None,
            menu_type: "menu".into(),
            sort: 0,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system".into(),
            parent_id: None,
            title: "系统管理".into(),
            title_i18n: i18n_map("系统管理", "System"),
            path: None,
            component_key: None,
            permission: Some("system.user.access".into()),
            menu_type: "dir".into(),
            sort: 10,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.users".into(),
            parent_id: Some("system".into()),
            title: "用户管理".into(),
            title_i18n: i18n_map("用户管理", "Users"),
            path: Some("/system/users".into()),
            component_key: Some("system.users".into()),
            permission: Some("system.user.access".into()),
            menu_type: "menu".into(),
            sort: 11,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.roles".into(),
            parent_id: Some("system".into()),
            title: "角色管理".into(),
            title_i18n: i18n_map("角色管理", "Roles"),
            path: Some("/system/roles".into()),
            component_key: Some("system.roles".into()),
            permission: Some("system.role.access".into()),
            menu_type: "menu".into(),
            sort: 12,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.menus".into(),
            parent_id: Some("system".into()),
            title: "菜单管理".into(),
            title_i18n: i18n_map("菜单管理", "Menus"),
            path: Some("/system/menus".into()),
            component_key: Some("system.menus".into()),
            permission: Some("system.menu.access".into()),
            menu_type: "menu".into(),
            sort: 13,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.depts".into(),
            parent_id: Some("system".into()),
            title: "部门管理".into(),
            title_i18n: i18n_map("部门管理", "Departments"),
            path: Some("/system/depts".into()),
            component_key: Some("system.depts".into()),
            permission: Some("system.dept.access".into()),
            menu_type: "menu".into(),
            sort: 14,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.dicts".into(),
            parent_id: Some("system".into()),
            title: "字典管理".into(),
            title_i18n: i18n_map("字典管理", "Dictionaries"),
            path: Some("/system/dicts".into()),
            component_key: Some("system.dicts".into()),
            permission: Some("system.dict.access".into()),
            menu_type: "menu".into(),
            sort: 15,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "system.params".into(),
            parent_id: Some("system".into()),
            title: "系统参数".into(),
            title_i18n: i18n_map("系统参数", "Parameters"),
            path: Some("/system/params".into()),
            component_key: Some("system.params".into()),
            permission: Some("system.param.access".into()),
            menu_type: "menu".into(),
            sort: 16,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "monitor".into(),
            parent_id: None,
            title: "监控".into(),
            title_i18n: i18n_map("监控", "Monitoring"),
            path: None,
            component_key: None,
            permission: Some("system.session.access".into()),
            menu_type: "dir".into(),
            sort: 20,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "monitor.sessions".into(),
            parent_id: Some("monitor".into()),
            title: "在线会话".into(),
            title_i18n: i18n_map("在线会话", "Sessions"),
            path: Some("/monitor/sessions".into()),
            component_key: Some("monitor.sessions".into()),
            permission: Some("system.session.access".into()),
            menu_type: "menu".into(),
            sort: 21,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "monitor.login_logs".into(),
            parent_id: Some("monitor".into()),
            title: "登录日志".into(),
            title_i18n: i18n_map("登录日志", "Login logs"),
            path: Some("/monitor/login-logs".into()),
            component_key: Some("monitor.login_logs".into()),
            permission: Some("system.login_log.access".into()),
            menu_type: "menu".into(),
            sort: 22,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "monitor.audit".into(),
            parent_id: Some("monitor".into()),
            title: "操作审计".into(),
            title_i18n: i18n_map("操作审计", "Audit"),
            path: Some("/monitor/audit".into()),
            component_key: Some("monitor.audit".into()),
            permission: Some("audit.read".into()),
            menu_type: "menu".into(),
            sort: 23,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "monitor.server".into(),
            parent_id: Some("monitor".into()),
            title: "服务器监控".into(),
            title_i18n: i18n_map("服务器监控", "Server"),
            path: Some("/monitor/server".into()),
            component_key: Some("monitor.server".into()),
            permission: Some("system.monitor.access".into()),
            menu_type: "menu".into(),
            sort: 24,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "profile".into(),
            parent_id: None,
            title: "个人中心".into(),
            title_i18n: i18n_map("个人中心", "Profile"),
            path: Some("/profile".into()),
            component_key: Some("profile".into()),
            permission: None,
            menu_type: "menu".into(),
            sort: 90,
            plugin_id: PLUGIN_ID.into(),
        },
    ]
}

/// Apply menu seeds into catalog (idempotent insert; existing rows win).
pub async fn apply_menu_seeds(catalog: &dyn CatalogStore, seeds: &[MenuSeed]) -> CatalogResult<()> {
    for s in seeds {
        catalog
            .upsert_menu_seed(MenuRecord {
                id: s.id.clone(),
                parent_id: s.parent_id.clone(),
                title: s.title.clone(),
                title_i18n: s.title_i18n.clone(),
                path: s.path.clone(),
                component_key: s.component_key.clone(),
                permission: s.permission.clone(),
                menu_type: s.menu_type.clone(),
                sort: s.sort,
                visible: true,
                plugin_id: Some(s.plugin_id.clone()),
            })
            .await?;
    }
    Ok(())
}

/// Audit metadata for routes that write system config directly (no AdminRuntime
/// resource). Reads are authorized by the entity's own access permission.
fn system_audit_resources() -> Vec<ResourceDefinition> {
    let def = |id: &str, access: &str, fields: &[&str]| {
        ResourceDefinition::new(id, access).fields(fields.iter().copied())
    };
    vec![
        def(
            "system.users",
            "system.user.access",
            &[
                "id",
                "username",
                "status",
                "permissions",
                "perm_version",
                "attrs",
                "allowed_entries",
                "role_ids",
                "dept_id",
                "locale",
            ],
        ),
        def(
            "system.roles",
            "system.role.access",
            &["id", "name", "permissions", "menu_ids", "remark"],
        ),
        def(
            "system.menus",
            "system.menu.access",
            &[
                "id",
                "parent_id",
                "title",
                "title_i18n",
                "path",
                "component_key",
                "permission",
                "menu_type",
                "sort",
                "visible",
                "plugin_id",
            ],
        ),
        def(
            "system.depts",
            "system.dept.access",
            &["id", "parent_id", "name", "sort", "status"],
        ),
        def(
            "system.dict_types",
            "system.dict.access",
            &["id", "code", "name"],
        ),
        def(
            "system.dict_items",
            "system.dict.access",
            &["id", "type_code", "label", "label_i18n", "value", "sort"],
        ),
        def(
            "system.params",
            "system.param.access",
            &["id", "key", "value", "remark"],
        ),
        def(
            "system.sessions",
            "system.session.access",
            &[
                "id",
                "user_id",
                "entry_id",
                "perm_version",
                "created_at_unix",
                "expires_at_unix",
            ],
        ),
    ]
}

pub struct SystemPlugin;

fn system_descriptors() -> Vec<ContributionDescriptor> {
    let mut out = Vec::new();
    for menu in default_menu_seeds() {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Menu,
            menu.id,
        ));
    }
    for code in system_permission_codes() {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Permission,
            code,
        ));
    }
    for def in system_audit_resources() {
        out.push(ContributionDescriptor::owned(
            PLUGIN_ID,
            ContributionKind::Resource,
            def.id.clone(),
        ));
    }
    out.push(ContributionDescriptor::owned(
        PLUGIN_ID,
        ContributionKind::Route,
        "GET /admin/system/*",
    ));
    out
}

fn system_manifest() -> PluginManifest {
    let mut m = PluginManifest::native(PLUGIN_ID, env!("CARGO_PKG_VERSION"));
    m.capabilities = vec![
        "menu".into(),
        "permission".into(),
        "resource".into(),
        "route".into(),
    ];
    m
}

impl PluginModule for SystemPlugin {
    fn manifest(&self) -> PluginManifest {
        system_manifest()
    }

    fn descriptors(&self) -> Vec<ContributionDescriptor> {
        system_descriptors()
    }
}

impl Module for SystemPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.record_contributions(system_descriptors());
            bag.push_permissions(system_permission_codes());
            bag.push_menus(default_menu_seeds());
            for def in system_audit_resources() {
                bag.push_audit_resource(def);
            }
            // Routes are split public/protected; host merges with auth layers.
            // Bag carries protected routes; public login is mounted by host via public_routes().
            bag.merge_router(protected_routes());
        })
    }

    fn initialize<'a>(
        &'a self,
        _ctx: &'a ModuleInitContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }

    fn shutdown<'a>(
        &'a self,
        _ctx: &'a ModuleShutdownContext,
    ) -> Pin<Box<dyn Future<Output = ModuleResult<()>> + Send + 'a>> {
        Box::pin(async { Ok(()) })
    }
}
