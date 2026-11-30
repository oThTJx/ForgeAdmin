//! System plugin: auth + org + menus + dicts + params + sessions + audit.

mod catalog;
mod routes;

pub use catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, LoginLogRecord, MenuRecord, ParamRecord, RoleRecord,
    SystemCatalog, UserProfileExtra,
};
pub use routes::{
    protected_routes, public_routes, SharedCatalog, SharedHasher, SharedInvalidation, SharedSessions,
    SharedUsers,
};

use forge_module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleRegistrar, ModuleResult, ModuleShutdownContext,
};
use forge_plugin_api::{merge_admin_bag, MenuSeed, MigrationFragment};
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
        "audit.read",
    ]
}

pub fn default_menu_seeds() -> Vec<MenuSeed> {
    vec![
        MenuSeed {
            id: "dashboard".into(),
            parent_id: None,
            title: "工作台".into(),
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
            path: Some("/monitor/audit".into()),
            component_key: Some("monitor.audit".into()),
            permission: Some("audit.read".into()),
            menu_type: "menu".into(),
            sort: 23,
            plugin_id: PLUGIN_ID.into(),
        },
        MenuSeed {
            id: "profile".into(),
            parent_id: None,
            title: "个人中心".into(),
            path: Some("/profile".into()),
            component_key: Some("profile".into()),
            permission: None,
            menu_type: "menu".into(),
            sort: 90,
            plugin_id: PLUGIN_ID.into(),
        },
    ]
}

/// Apply menu seeds into catalog (idempotent insert).
pub fn apply_menu_seeds(catalog: &SystemCatalog, seeds: &[MenuSeed]) {
    for s in seeds {
        catalog.upsert_menu_seed(MenuRecord {
            id: s.id.clone(),
            parent_id: s.parent_id.clone(),
            title: s.title.clone(),
            path: s.path.clone(),
            component_key: s.component_key.clone(),
            permission: s.permission.clone(),
            menu_type: s.menu_type.clone(),
            sort: s.sort,
            visible: true,
            plugin_id: Some(s.plugin_id.clone()),
        });
    }
}

pub struct SystemPlugin;

impl Module for SystemPlugin {
    fn descriptor(&self) -> ModuleDescriptor {
        ModuleDescriptor::new(PLUGIN_ID)
    }

    fn register(&self, registrar: &mut ModuleRegistrar<'_>) -> ModuleResult<()> {
        merge_admin_bag(registrar, |bag| {
            bag.push_permissions(system_permission_codes());
            bag.push_menus(default_menu_seeds());
            bag.push_migration(MigrationFragment {
                plugin_id: PLUGIN_ID.into(),
                version: 1,
                name: "system_placeholder".into(),
                sql: "-- system catalog is in-process for v1; users/sessions use forge-auth schema",
            });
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
