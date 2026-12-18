//! System Module: auth + org + menus + dicts + sessions + audit.

pub mod app_catalog;
pub use forge_admin_runtime::approvals;
pub mod entitlement;
pub mod oidc;
pub mod permission_catalog;
pub mod saml;
pub mod scim;
pub mod tenant_lifecycle;
pub use scim::{MemoryScimStore, ScimStore};
pub mod data_authz;
pub mod read_model;
pub use forge_admin_runtime::usage;
pub mod app_shell_index;
mod authz_guard;
pub mod authz_sync;
mod captcha;
mod catalog;
mod config_validate;
pub mod deployment_role_templates;
pub mod dept_scope;
pub mod effective_auth;
pub mod enterprise_auth;
pub mod entitlement_sync;
pub mod impersonation;
pub mod menu_projection;
pub mod menu_tree;
pub mod menu_validate;
mod notifications;
pub mod owner;
mod paging;
pub mod platform_invite;
pub mod platform_only_menus;
pub mod product_catalog;
pub mod role_model;
pub mod routes;
mod saved_views;
pub mod shell_resolver;
mod sys_monitor;
pub mod tenant;
pub mod tenant_provision;
pub mod tenant_rbac;

pub use authz_guard::{
    actor_covers, is_builtin_user, reject_protected_attrs, validate_scope_escalation,
    validate_user_mutation, would_remove_last_super_admin, UserMutationCheck, BUILTIN_USER_ID,
    PROTECTED_ATTR_KEYS,
};
pub use config_validate::{validate_dict_item, validate_dict_type};
pub use deployment_role_templates::{
    all_template_menu_ids, assert_templates_within_control_ceiling, is_deployment_role_template,
    role_record_for_template, DeploymentRoleTemplate, DEPLOYMENT_ROLE_TEMPLATES,
    DEPLOY_CHANNEL_OPS_ID, DEPLOY_READONLY_AUDIT_ID, DEPLOY_READONLY_SUPPORT_ID,
    DEPLOY_TENANT_PROVISIONER_ID,
};
pub use owner::{ensure_owner_role, is_owner_role_id, owner_role_id};
pub use platform_invite::{
    ActivationBackend, InviteOutboxEvent, MemoryActivationBackend, PlatformInviteLedger,
    SharedPlatformInviteLedger,
};
pub use tenant::{is_super_admin, is_super_admin_actor, SharedTenantScope, TenantScope};

#[cfg(feature = "postgres")]
mod pg_catalog;

#[cfg(feature = "postgres")]
pub use pg_catalog::pg_activation::PgActivationBackend;

#[cfg(feature = "postgres")]
mod idempotency_pg;

#[cfg(feature = "postgres")]
pub use idempotency_pg::{PgIdempotencyStore, SCHEMA_SQL as PG_IDEMPOTENCY_SCHEMA_SQL};

pub use captcha::{
    new_slider_challenge, verify_slider_code, CaptchaChallenge, CaptchaSettings, CaptchaStore,
    MemoryCaptchaStore, SliderChallengeImages, CAPTCHA_TTL_SECS, PASS_MARK, SLIDER_TOLERANCE,
};

#[cfg(feature = "postgres")]
pub use captcha::{PgCaptchaStore, PG_CAPTCHA_SCHEMA_SQL};

#[cfg(feature = "redis")]
pub use captcha::RedisCaptchaStore;

pub use notifications::PG_NOTIFICATIONS_SCHEMA_SQL;

pub use saved_views::{
    MemorySavedViewStore, SavedView, SavedViewCreate, SavedViewPatch, SavedViewStore,
    SavedViewVisibility, SharedSavedViews, SAVED_VIEW_SHARE_PERMISSION,
};

#[cfg(feature = "postgres")]
pub use saved_views::{PgSavedViewStore, PG_SAVED_VIEWS_SCHEMA_SQL};

pub use app_catalog::{
    app_key_for_module, app_key_for_owner, app_keys_for_owner, resolve_menu_app_key, AppCatalog,
    AppEntry, SharedAppCatalog, APP_KEY_PREFIX, PLATFORM_APP_KEY,
};
pub use app_shell_index::{AppShellIndex, AppShellView, ShellPackProjection};
pub use catalog::ProductStore;
pub use catalog::{
    active_membership, active_membership_at, ensure_platform_assignment_allowed,
    ensure_tenant_assignment_allowed, tenant_product_instance_id, validate_membership_domain,
    validate_role_domain, CatalogFuture, CatalogResult, CatalogStore, ConfigStore, DashboardStore,
    DeptRecord, DeptStore, DictItemRecord, DictTypeRecord, DictionaryStore, LoginLogRecord,
    LoginLogStore, MembershipStatus, MembershipStore, MemoryCatalog, MemoryMembershipStore,
    MenuRecord, MenuSeedSyncReport, MenuStore, MenuWrite, ProvisionedTenant, RoleRecord, RoleScope,
    RoleStore, TenantProductInstance, TenantProductStatus, TenantRecord, TenantStatus, TenantStore,
    UserTenantMembership, PLATFORM_ROLE_REQUIRES_PLATFORM_USER,
    TENANT_MEMBERSHIP_REQUIRES_TENANT_USER,
};
pub use entitlement::entitled_app_keys;
pub use entitlement_sync::EntitlementSync;
pub use menu_projection::{drop_empty_synthetic_dirs, project_shell_menus};
pub use menu_tree::{authorized_menu_tree, build_menu_tree, MenuTreeNode};
pub use menu_validate::{
    canonicalize_menu_path, validate_menu, validate_menu_app_domain, validate_menu_delete,
    MenuValidationError,
};
pub use product_catalog::{
    HostedFeatures, Product, ProductCatalog, ProductInclude, ProductRegistry,
    SharedProductRegistry, PRODUCT_CATALOG_CHANNEL,
};
pub use role_model::{
    effective_scope, permissions_from_roles, validate_role_grants, DataScope, RoleStatus,
    SCOPE_ATTR, SCOPE_DEPTS_ATTR,
};
pub use shell_resolver::{SharedShellResolver, ShellResolver};

pub use enterprise_auth::{
    migration_fragments as enterprise_auth_migration_fragments, ApiKeyStore, MemoryApiKeyStore,
    MemoryMfaPendingStore, MemoryTotpStore, MemoryWebAuthnCredStore, MfaPendingStore,
    MfaPendingTicket, SharedApiKeys, SharedMfaPending, SharedTotpStore, SharedWebAuthnCreds,
    TotpStore, WebAuthnCredStore, SCHEMA_SQL as PG_ENTERPRISE_AUTH_SCHEMA_SQL,
};
#[cfg(feature = "postgres")]
pub use enterprise_auth::{PgApiKeyStore, PgMfaPendingStore, PgTotpStore, PgWebAuthnCredStore};
#[cfg(feature = "postgres")]
pub use pg_catalog::PgCatalog;

pub use routes::{
    protected_route_catalog, protected_routes, public_routes, PeerAddr, SharedAdminRuntime,
    SharedCaptchas, SharedCatalog, SharedHasher, SharedInvalidation, SharedPermissionCodes,
    SharedPublisher, SharedSessions, SharedTotpVerifier, SharedUsers, SharedWebAuthn, SystemState,
    PRODUCT_SCOPE_DENIED, PRODUCT_SELECTION_REQUIRED,
};

use forge_admin_runtime::{
    button_seed, AdminActionSpec, AdminFieldSpec, AdminResourceSpec, MenuSeed,
};
use forge_assembly::{ContributedModule, ModuleContributions};
use forge_contracts::admin::{RelationKind, RelationSpec, ResourceViews, ViewKind, ViewSpec};
use forge_kernel::module::{
    Module, ModuleDescriptor, ModuleInitContext, ModuleResult, ModuleShutdownContext,
};
use std::future::Future;
use std::pin::Pin;

pub use forge_admin_runtime::i18n_map;
pub use forge_admin_runtime::MenuSurface;

pub const MODULE_ID: &str = "forge.module.system";

/// Whether this binary compiled the control / platform-console shell.
///
/// Strip SKUs omit `platform-console`: deployment principals must not land on
/// `scope=control`, and console routes/seeds stay absent (design §4.3).
pub const fn control_shell_available() -> bool {
    cfg!(feature = "platform-console")
}

/// Permission codes contributed by this module.
///
/// Data scope (`dept` / `all`) lives in role attrs (`data_scope`,
/// `scope.dept_ids`), never as a `<resource>.scope.*` permission code.
///
/// Platform-console codes (tenant / menu / product management) are published
/// only with the `platform-console` feature, matching their menu seeds.
pub fn system_permission_codes() -> Vec<&'static str> {
    #[cfg_attr(not(feature = "platform-console"), allow(unused_mut))]
    let mut codes = vec![
        "*",
        "system.user.access",
        "system.user.create",
        "system.user.update",
        "system.user.delete",
        "system.role.access",
        "system.role.update",
        "system.role.delete",
        "system.dept.access",
        "system.dept.update",
        "system.dept.delete",
        "system.dict.access",
        "system.dict.update",
        "system.dict.delete",
        "system.login_log.access",
        "system.session.access",
        "system.session.kick",
        "system.monitor.access",
        "system.apikey.manage",
        "audit.read",
        "admin.saved_views.share",
    ];
    #[cfg(feature = "platform-console")]
    codes.extend([
        "system.tenant.access",
        "system.tenant.create",
        "system.tenant.update",
        "system.tenant.delete",
        "system.menu.access",
        "system.menu.update",
        "system.menu.delete",
        "system.product.access",
        "system.product.update",
        "platform.users.invite",
    ]);
    codes
}

/// Platform application picker metadata (not a navigation menu).
pub fn platform_application_surface() -> forge_admin_runtime::ApplicationSurface {
    forge_admin_runtime::ApplicationSurface {
        title: "平台管理".into(),
        title_i18n: i18n_map("平台管理", "Platform"),
        icon: Some("ri:settings-4-line".into()),
        sort: 900,
        home_path: "/dashboard".into(),
        includes: forge_admin_runtime::ShellIncludes::default(),
    }
}

fn default_menu_seeds() -> Vec<MenuSeed> {
    let mut menus = vec![
        MenuSeed {
            id: "dashboard".into(),
            surface: Some(MenuSurface::Control),
            parent_id: None,
            title: "工作台".into(),
            title_i18n: i18n_map("工作台", "Dashboard"),
            // Avoid path "/" which confuses client routers / active keys.
            path: Some("/dashboard".into()),
            component_key: Some("dashboard".into()),
            permission: None,
            menu_type: "menu".into(),
            sort: 0,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:dashboard-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system".into(),
            surface: Some(MenuSurface::Base),
            parent_id: None,
            title: "身份与权限".into(),
            title_i18n: i18n_map("身份与权限", "Identity & access"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            sort: 20,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:settings-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.users".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("system".into()),
            title: "用户管理".into(),
            title_i18n: i18n_map("用户管理", "Users"),
            path: Some("/system/users".into()),
            component_key: Some("system.users".into()),
            permission: Some("system.user.access".into()),
            menu_type: "menu".into(),
            sort: 11,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:user-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.roles".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("system".into()),
            title: "角色管理".into(),
            title_i18n: i18n_map("角色管理", "Roles"),
            path: Some("/system/roles".into()),
            component_key: Some("system.roles".into()),
            permission: Some("system.role.access".into()),
            menu_type: "menu".into(),
            sort: 12,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:shield-user-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.depts".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("system".into()),
            title: "部门管理".into(),
            title_i18n: i18n_map("部门管理", "Departments"),
            path: Some("/system/depts".into()),
            component_key: Some("system.depts".into()),
            permission: Some("system.dept.access".into()),
            menu_type: "menu".into(),
            sort: 14,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:organization-chart".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.dicts".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("system".into()),
            title: "字典管理".into(),
            title_i18n: i18n_map("字典管理", "Dictionaries"),
            path: Some("/system/dicts".into()),
            component_key: Some("system.dicts".into()),
            permission: Some("system.dict.access".into()),
            menu_type: "menu".into(),
            sort: 15,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:book-2-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "monitor".into(),
            surface: Some(MenuSurface::Control),
            parent_id: None,
            title: "监控".into(),
            title_i18n: i18n_map("监控", "Monitoring"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            sort: 40,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:computer-line".into()),
            ..MenuSeed::default()
        },
        // Parent for task / storage / messaging leaves (MineAdmin-style 运维分组).
        MenuSeed {
            id: "ops".into(),
            surface: Some(MenuSurface::Base),
            parent_id: None,
            title: "平台运维".into(),
            title_i18n: i18n_map("平台运维", "Platform operations"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            sort: 30,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:tools-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "monitor.sessions".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("monitor".into()),
            title: "在线会话".into(),
            title_i18n: i18n_map("在线会话", "Sessions"),
            path: Some("/monitor/sessions".into()),
            component_key: Some("monitor.sessions".into()),
            permission: Some("system.session.access".into()),
            menu_type: "menu".into(),
            sort: 21,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:user-shared-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "monitor.login_logs".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("monitor".into()),
            title: "登录日志".into(),
            title_i18n: i18n_map("登录日志", "Login logs"),
            path: Some("/monitor/login-logs".into()),
            component_key: Some("monitor.login_logs".into()),
            permission: Some("system.login_log.access".into()),
            menu_type: "menu".into(),
            sort: 22,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:login-box-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "monitor.audit".into(),
            surface: Some(MenuSurface::Base),
            parent_id: Some("monitor".into()),
            title: "操作审计".into(),
            title_i18n: i18n_map("操作审计", "Audit"),
            path: Some("/monitor/audit".into()),
            component_key: Some("monitor.audit".into()),
            permission: Some("audit.read".into()),
            menu_type: "menu".into(),
            sort: 23,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:file-list-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "monitor.server".into(),
            surface: Some(MenuSurface::Control),
            parent_id: Some("monitor".into()),
            title: "服务器监控".into(),
            title_i18n: i18n_map("服务器监控", "Server"),
            path: Some("/monitor/server".into()),
            component_key: Some("monitor.server".into()),
            permission: Some("system.monitor.access".into()),
            menu_type: "menu".into(),
            sort: 24,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:server-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "profile".into(),
            surface: Some(MenuSurface::Base),
            parent_id: None,
            title: "个人中心".into(),
            title_i18n: i18n_map("个人中心", "Profile"),
            path: Some("/profile".into()),
            component_key: Some("profile".into()),
            permission: None,
            menu_type: "menu".into(),
            sort: 90,
            owner_id: MODULE_ID.into(),
            icon: Some("ri:user-settings-line".into()),
            visible: false,
            ..MenuSeed::default()
        },
        // Hidden parent for cross-page capability grants (API keys, saved-view
        // sharing) that have no page of their own.
        MenuSeed {
            id: "capabilities".into(),
            surface: Some(MenuSurface::Control),
            parent_id: None,
            title: "全局能力".into(),
            title_i18n: i18n_map("全局能力", "Global capabilities"),
            permission: None,
            menu_type: "dir".into(),
            sort: 99,
            enabled: true,
            visible: false,
            owner_id: MODULE_ID.into(),
            ..MenuSeed::default()
        },
    ];
    // Platform-console navigation (tenant / menu / product / application
    // management) ships only in the platform SKU.
    #[cfg(feature = "platform-console")]
    {
        menus.extend([
            MenuSeed {
                id: "system.tenants".into(),
                surface: Some(MenuSurface::Control),
                parent_id: Some("system".into()),
                title: "租户管理".into(),
                title_i18n: i18n_map("租户管理", "Tenants"),
                path: Some("/system/tenants".into()),
                component_key: Some("system.tenants".into()),
                permission: Some("system.tenant.access".into()),
                menu_type: "menu".into(),
                sort: 10,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:building-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "system.menus".into(),
                surface: Some(MenuSurface::Control),
                parent_id: Some("system".into()),
                title: "菜单管理".into(),
                title_i18n: i18n_map("菜单管理", "Menus"),
                path: Some("/system/menus".into()),
                component_key: Some("system.menus".into()),
                permission: Some("system.menu.access".into()),
                menu_type: "menu".into(),
                sort: 13,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:menu-line".into()),
                ..MenuSeed::default()
            },
            MenuSeed {
                id: "system.products".into(),
                surface: Some(MenuSurface::Control),
                parent_id: Some("system".into()),
                title: "产品目录".into(),
                title_i18n: i18n_map("产品目录", "Products"),
                path: Some("/system/products".into()),
                component_key: Some("system.products".into()),
                permission: Some("system.product.access".into()),
                menu_type: "menu".into(),
                sort: 16,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:price-tag-3-line".into()),
                ..MenuSeed::default()
            },
            button_seed(
                "system.products",
                "system.product.update",
                "编辑产品",
                "Edit products",
                1,
                MODULE_ID,
                MenuSurface::Control,
            ),
            MenuSeed {
                id: "system.apps".into(),
                surface: Some(MenuSurface::Control),
                parent_id: None,
                title: "应用管理".into(),
                title_i18n: i18n_map("应用管理", "Applications"),
                path: Some("/system/apps".into()),
                component_key: Some("system.apps".into()),
                permission: None,
                menu_type: "menu".into(),
                sort: 25,
                owner_id: MODULE_ID.into(),
                icon: Some("ri:apps-2-line".into()),
                ..MenuSeed::default()
            },
        ]);
    }
    menus.extend(system_button_seeds());
    menus
}

/// Published action codes without a page of their own, as
/// `(parent node, permission, title zh, title en, sort)`.
const SYSTEM_BUTTONS: &[(&str, &str, &str, &str, i32, MenuSurface)] = &[
    (
        "system.users",
        "system.user.create",
        "新增用户",
        "Create user",
        1,
        MenuSurface::Base,
    ),
    (
        "system.users",
        "system.user.update",
        "编辑用户",
        "Update user",
        2,
        MenuSurface::Base,
    ),
    (
        "system.users",
        "system.user.delete",
        "删除用户",
        "Delete user",
        3,
        MenuSurface::Base,
    ),
    (
        "system.roles",
        "system.role.update",
        "保存角色",
        "Save role",
        1,
        MenuSurface::Base,
    ),
    (
        "system.roles",
        "system.role.delete",
        "删除角色",
        "Delete role",
        2,
        MenuSurface::Base,
    ),
    (
        "system.depts",
        "system.dept.update",
        "保存部门",
        "Save department",
        1,
        MenuSurface::Base,
    ),
    (
        "system.depts",
        "system.dept.delete",
        "删除部门",
        "Delete department",
        2,
        MenuSurface::Base,
    ),
    (
        "system.dicts",
        "system.dict.update",
        "保存字典",
        "Save dictionary",
        1,
        MenuSurface::Base,
    ),
    (
        "system.dicts",
        "system.dict.delete",
        "删除字典",
        "Delete dictionary",
        2,
        MenuSurface::Base,
    ),
    (
        "monitor.sessions",
        "system.session.kick",
        "强制下线",
        "Kick session",
        1,
        MenuSurface::Control,
    ),
    (
        "capabilities",
        "system.apikey.manage",
        "管理 API 密钥",
        "Manage API keys",
        1,
        MenuSurface::Control,
    ),
    (
        "capabilities",
        "admin.saved_views.share",
        "共享列表视图",
        "Share saved views",
        2,
        MenuSurface::Control,
    ),
];

/// Platform-console button seeds (tenant / menu management), same tuple shape
/// as [`SYSTEM_BUTTONS`]; compiled only with `platform-console`.
#[cfg(feature = "platform-console")]
const PLATFORM_CONSOLE_BUTTONS: &[(&str, &str, &str, &str, i32, MenuSurface)] = &[
    (
        // Control-only button under a base page (design §3 / Task 26).
        "system.users",
        "platform.users.invite",
        "邀请平台用户",
        "Invite platform user",
        10,
        MenuSurface::Control,
    ),
    (
        "system.tenants",
        "system.tenant.create",
        "新增租户",
        "Create tenant",
        1,
        MenuSurface::Control,
    ),
    (
        "system.tenants",
        "system.tenant.update",
        "编辑租户",
        "Update tenant",
        2,
        MenuSurface::Control,
    ),
    (
        "system.tenants",
        "system.tenant.delete",
        "删除租户",
        "Delete tenant",
        3,
        MenuSurface::Control,
    ),
    (
        "system.menus",
        "system.menu.update",
        "保存菜单",
        "Save menu",
        1,
        MenuSurface::Control,
    ),
    (
        "system.menus",
        "system.menu.delete",
        "删除菜单",
        "Delete menu",
        2,
        MenuSurface::Control,
    ),
];

fn system_button_seeds() -> Vec<MenuSeed> {
    let seed =
        |&(parent, code, zh, en, sort, surface): &(&str, &str, &str, &str, i32, MenuSurface)| {
            button_seed(parent, code, zh, en, sort, MODULE_ID, surface)
        };
    #[cfg_attr(not(feature = "platform-console"), allow(unused_mut))]
    let mut seeds: Vec<MenuSeed> = SYSTEM_BUTTONS.iter().map(seed).collect();
    #[cfg(feature = "platform-console")]
    seeds.extend(PLATFORM_CONSOLE_BUTTONS.iter().map(seed));
    seeds
}

/// Convert a seed into a catalog row (owner always set; `admin_edited` false).
pub fn menu_seed_to_record(seed: &MenuSeed) -> MenuRecord {
    MenuRecord {
        id: seed.id.clone(),
        parent_id: seed.parent_id.clone(),
        title: seed.title.clone(),
        title_i18n: seed.title_i18n.clone(),
        menu_type: seed.menu_type.clone(),
        path: seed.path.clone(),
        component_key: seed.component_key.clone(),
        permission: seed.permission.clone(),
        icon: seed.icon.clone(),
        redirect: seed.redirect.clone(),
        active_path: seed.active_path.clone(),
        link_url: seed.link_url.clone(),
        iframe: seed.iframe,
        enabled: seed.enabled,
        visible: seed.visible,
        keep_alive: seed.keep_alive,
        fixed_tab: seed.fixed_tab,
        hide_tab: seed.hide_tab,
        always_show: seed.always_show,
        badge_dot: seed.badge_dot,
        badge_text: seed.badge_text.clone(),
        query_params: seed.query_params.clone(),
        description: seed.description.clone(),
        sort: seed.sort,
        owner_id: Some(seed.owner_id.clone()),
        surface: seed.surface.unwrap_or(crate::MenuSurface::Control),
        admin_edited: false,
    }
}

/// Effective surface of one seed: explicit surface wins; otherwise inherit the
/// parent (buttons); unknown parents fail closed to `Control`.
fn resolve_seed_surface(
    seed: &MenuSeed,
    by_id: &std::collections::HashMap<&str, &MenuSeed>,
) -> crate::MenuSurface {
    if let Some(surface) = seed.surface {
        return surface;
    }
    let mut cursor = seed.parent_id.as_deref();
    let mut seen = std::collections::HashSet::new();
    while let Some(parent_id) = cursor {
        if !seen.insert(parent_id) {
            break;
        }
        let Some(parent) = by_id.get(parent_id) else {
            break;
        };
        if let Some(surface) = parent.surface {
            return surface;
        }
        cursor = parent.parent_id.as_deref();
    }
    crate::MenuSurface::Control
}

/// Sync active menu seeds and prune stale owner rows (single catalog transaction).
///
/// Fail closed when a seed references a `parent_id` that is not in the merged
/// seed set (prevents orphan trees after app-root / hosted remounts).
pub async fn apply_menu_seeds(
    catalog: &dyn CatalogStore,
    active_owner_ids: &[String],
    seeds: &[MenuSeed],
) -> CatalogResult<MenuSeedSyncReport> {
    let ids: std::collections::HashSet<&str> = seeds.iter().map(|s| s.id.as_str()).collect();
    for seed in seeds {
        if let Some(parent) = seed.parent_id.as_deref() {
            if !ids.contains(parent) {
                return Err(format!(
                    "menu seed `{}` parent `{}` missing from merged seed set",
                    seed.id, parent
                ));
            }
        }
    }
    let by_id: std::collections::HashMap<&str, &MenuSeed> =
        seeds.iter().map(|seed| (seed.id.as_str(), seed)).collect();
    let records: Vec<MenuRecord> = seeds
        .iter()
        .map(|seed| {
            let mut record = menu_seed_to_record(seed);
            record.surface = resolve_seed_surface(seed, &by_id);
            record
        })
        .collect();
    catalog.sync_menu_seeds(active_owner_ids, records).await
}

fn system_views(list: &[&str], form: &[&str]) -> ResourceViews {
    let list_fields: Vec<String> = list.iter().map(|s| (*s).to_string()).collect();
    let form_fields: Vec<String> = form.iter().map(|s| (*s).to_string()).collect();
    ResourceViews {
        list: ViewSpec {
            kind: ViewKind::List,
            enabled: true,
            component_key: None,
            fields: list_fields.clone(),
            labels: None,
        },
        create: ViewSpec {
            kind: ViewKind::Create,
            enabled: true,
            component_key: None,
            fields: form_fields.clone(),
            labels: None,
        },
        edit: ViewSpec {
            kind: ViewKind::Edit,
            enabled: true,
            component_key: None,
            fields: form_fields,
            labels: None,
        },
        detail: ViewSpec {
            kind: ViewKind::Detail,
            enabled: true,
            component_key: None,
            fields: list_fields,
            labels: None,
        },
    }
}

fn system_crud(
    id: &str,
    access: &str,
    create: &str,
    update: &str,
    delete: &str,
) -> AdminResourceSpec {
    AdminResourceSpec::new(id, access)
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission(create))
        .action(AdminActionSpec::record("update").permission(update))
        .action(AdminActionSpec::record("delete").permission(delete))
}

/// Platform-console tenant resource CRUD metadata (compiled only with
/// `platform-console`; the mount prefix `/admin/system.tenants` is gated with it).
#[cfg(feature = "platform-console")]
fn tenant_audit_resource() -> AdminResourceSpec {
    let tenants = system_crud(
        "system.tenants",
        "system.tenant.access",
        "system.tenant.create",
        "system.tenant.update",
        "system.tenant.delete",
    )
    .field(AdminFieldSpec::text("id").required().read_only())
    .field(AdminFieldSpec::text("name").required())
    .field(AdminFieldSpec::text("status"))
    .field(AdminFieldSpec::text("description"))
    .field(AdminFieldSpec::int("created_at").read_only())
    .field(AdminFieldSpec::int("updated_at").read_only())
    .field(AdminFieldSpec::int("user_count").read_only())
    .field(AdminFieldSpec::int("dept_count").read_only());
    let mut tenants = tenants;
    tenants.views = system_views(
        &[
            "id",
            "name",
            "status",
            "description",
            "user_count",
            "dept_count",
        ],
        &["name", "status", "description"],
    );
    tenants
}

/// Platform-console menu management resource CRUD metadata (compiled only with
/// `platform-console`; the mount prefix `/admin/system.menus` is gated with it).
#[cfg(feature = "platform-console")]
fn menu_audit_resource() -> AdminResourceSpec {
    let mut menus = system_crud(
        "system.menus",
        "system.menu.access",
        "system.menu.update",
        "system.menu.update",
        "system.menu.delete",
    )
    .field(AdminFieldSpec::text("id").required().read_only())
    .field(AdminFieldSpec::text("parent_id"))
    .field(AdminFieldSpec::text("title").required())
    .field(AdminFieldSpec::json("title_i18n"))
    .field(AdminFieldSpec::text("menu_type"))
    .field(AdminFieldSpec::text("path"))
    .field(AdminFieldSpec::text("component_key"))
    .field(AdminFieldSpec::text("permission"))
    .field(AdminFieldSpec::text("icon"))
    .field(AdminFieldSpec::text("redirect"))
    .field(AdminFieldSpec::text("active_path"))
    .field(AdminFieldSpec::text("link_url"))
    .field(AdminFieldSpec::bool("iframe"))
    .field(AdminFieldSpec::bool("enabled"))
    .field(AdminFieldSpec::bool("visible"))
    .field(AdminFieldSpec::bool("keep_alive"))
    .field(AdminFieldSpec::bool("fixed_tab"))
    .field(AdminFieldSpec::bool("hide_tab"))
    .field(AdminFieldSpec::bool("always_show"))
    .field(AdminFieldSpec::bool("badge_dot"))
    .field(AdminFieldSpec::text("badge_text"))
    .field(AdminFieldSpec::json("query_params"))
    .field(AdminFieldSpec::text("description"))
    .field(AdminFieldSpec::int("sort"))
    .field(AdminFieldSpec::text("owner_id").read_only())
    .relation(RelationSpec::belongs_to("parent_id", "system.menus", "id"));
    menus.views = system_views(
        &[
            "id",
            "parent_id",
            "title",
            "menu_type",
            "path",
            "icon",
            "enabled",
            "visible",
            "sort",
        ],
        &[
            "parent_id",
            "title",
            "title_i18n",
            "menu_type",
            "path",
            "component_key",
            "permission",
            "icon",
            "redirect",
            "active_path",
            "link_url",
            "iframe",
            "enabled",
            "visible",
            "keep_alive",
            "fixed_tab",
            "hide_tab",
            "always_show",
            "badge_dot",
            "badge_text",
            "query_params",
            "description",
            "sort",
        ],
    );
    menus
}

/// Audit metadata for routes that write system config directly (no AdminRuntime
/// resource). Reads are authorized by the entity's own access permission.
fn system_audit_resources() -> Vec<AdminResourceSpec> {
    let users = system_crud(
        "system.users",
        "system.user.access",
        "system.user.create",
        "system.user.update",
        "system.user.delete",
    )
    .field(AdminFieldSpec::text("id").required().read_only())
    .field(AdminFieldSpec::text("username").required())
    .field(AdminFieldSpec::text("tenant").read_only())
    .field(AdminFieldSpec::text("status"))
    .field(AdminFieldSpec::json("permissions"))
    .field(AdminFieldSpec::int("perm_version").read_only())
    .field(AdminFieldSpec::json("attrs"))
    .field(AdminFieldSpec::json("allowed_entries"))
    .field(AdminFieldSpec::json("role_ids"))
    .field(AdminFieldSpec::text("dept_id"))
    .field(AdminFieldSpec::text("locale"))
    .relation(RelationSpec::belongs_to("dept_id", "system.depts", "id"))
    .relation(RelationSpec {
        name: "roles".into(),
        kind: RelationKind::ManyToMany,
        local_key: "role_ids".into(),
        target_resource: "system.roles".into(),
        remote_key: "id".into(),
        label_field: Some("name".into()),
        search_fields: vec!["name".into()],
        readable: true,
        writable: true,
        nested_crud: false,
        labels: None,
    });
    let mut users = users;
    users.views = system_views(
        &["id", "username", "tenant", "status", "dept_id", "locale"],
        &[
            "username",
            "status",
            "role_ids",
            "dept_id",
            "locale",
            "permissions",
        ],
    );

    let roles = system_crud(
        "system.roles",
        "system.role.access",
        "system.role.update",
        "system.role.update",
        "system.role.delete",
    )
    .field(AdminFieldSpec::text("id").required().read_only())
    .field(AdminFieldSpec::text("name").required())
    .field(AdminFieldSpec::json("menu_ids"))
    .field(AdminFieldSpec::text("remark"))
    .field(AdminFieldSpec::text("status"))
    .field(AdminFieldSpec::int("sort"))
    .field(AdminFieldSpec::text("data_scope"))
    .field(AdminFieldSpec::json("dept_ids"))
    .field(AdminFieldSpec::bool("system").read_only());
    let mut roles = roles;
    roles.views = system_views(
        &["id", "name", "status", "data_scope", "sort", "remark"],
        &[
            "name",
            "remark",
            "status",
            "sort",
            "data_scope",
            "dept_ids",
            "menu_ids",
        ],
    );

    let depts = system_crud(
        "system.depts",
        "system.dept.access",
        "system.dept.update",
        "system.dept.update",
        "system.dept.delete",
    )
    .field(AdminFieldSpec::text("id").required().read_only())
    .field(AdminFieldSpec::text("parent_id"))
    .field(AdminFieldSpec::text("name").required())
    .field(AdminFieldSpec::int("sort"))
    .field(AdminFieldSpec::text("status"))
    .field(AdminFieldSpec::text("tenant_id").read_only())
    .relation(RelationSpec::belongs_to("parent_id", "system.depts", "id"))
    .relation(RelationSpec::has_many(
        "users",
        "id",
        "system.users",
        "dept_id",
    ));
    let mut depts = depts;
    depts.views = system_views(
        &["id", "parent_id", "name", "tenant_id", "sort", "status"],
        &["parent_id", "name", "tenant_id", "sort", "status"],
    );

    let dict_types = AdminResourceSpec::new("system.dict_types", "system.dict.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission("system.dict.update"))
        .action(AdminActionSpec::record("update").permission("system.dict.update"))
        .action(AdminActionSpec::record("delete").permission("system.dict.delete"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("code").required())
        .field(AdminFieldSpec::text("name").required())
        .relation(RelationSpec::has_many(
            "items",
            "code",
            "system.dict_items",
            "type_code",
        ));
    let mut dict_types = dict_types;
    dict_types.views = system_views(&["id", "code", "name"], &["code", "name"]);

    let dict_items = AdminResourceSpec::new("system.dict_items", "system.dict.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("create").permission("system.dict.update"))
        .action(AdminActionSpec::record("update").permission("system.dict.update"))
        .action(AdminActionSpec::record("delete").permission("system.dict.delete"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("type_code").required())
        .field(AdminFieldSpec::text("label").required())
        .field(AdminFieldSpec::json("label_i18n"))
        .field(AdminFieldSpec::text("value").required())
        .field(AdminFieldSpec::int("sort"))
        .relation(RelationSpec::belongs_to(
            "type_code",
            "system.dict_types",
            "code",
        ));
    let mut dict_items = dict_items;
    dict_items.views = system_views(
        &["id", "type_code", "label", "value", "sort"],
        &["type_code", "label", "label_i18n", "value", "sort"],
    );

    let sessions = AdminResourceSpec::new("system.sessions", "system.session.access")
        .owner(MODULE_ID)
        .action(AdminActionSpec::record("delete").permission("system.session.kick"))
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("user_id").required())
        .field(AdminFieldSpec::text("entry_id"))
        .field(AdminFieldSpec::int("perm_version").read_only())
        .field(AdminFieldSpec::int("created_at_unix").read_only())
        .field(AdminFieldSpec::int("expires_at_unix").read_only())
        .relation(RelationSpec::belongs_to("user_id", "system.users", "id"));
    let mut sessions = sessions;
    sessions.views = system_views(
        &[
            "id",
            "user_id",
            "entry_id",
            "perm_version",
            "created_at_unix",
            "expires_at_unix",
        ],
        &[],
    );
    sessions.views.create.enabled = false;
    sessions.views.edit.enabled = false;

    let login_logs = AdminResourceSpec::new("system.login_logs", "system.login_log.access")
        .owner(MODULE_ID)
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::text("username"))
        .field(AdminFieldSpec::text("user_id"))
        .field(AdminFieldSpec::bool("success"))
        .field(AdminFieldSpec::text("message"))
        .field(AdminFieldSpec::int("at_unix").read_only())
        .field(AdminFieldSpec::text("entry"));
    let mut login_logs = login_logs;
    login_logs.views = system_views(
        &["id", "username", "success", "message", "at_unix", "entry"],
        &[],
    );
    login_logs.views.create.enabled = false;
    login_logs.views.edit.enabled = false;

    let audit = AdminResourceSpec::new("system.audit", "audit.read")
        .owner(MODULE_ID)
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::int("at_unix").read_only())
        .field(AdminFieldSpec::text("actor_user_id"))
        .field(AdminFieldSpec::text("resource_id"))
        .field(AdminFieldSpec::text("record_id"))
        .field(AdminFieldSpec::text("action"))
        .field(AdminFieldSpec::json("before").read_only())
        .field(AdminFieldSpec::json("after").read_only());
    let mut audit = audit;
    audit.views = system_views(
        &[
            "id",
            "at_unix",
            "actor_user_id",
            "resource_id",
            "record_id",
            "action",
        ],
        &[],
    );
    audit.views.create.enabled = false;
    audit.views.edit.enabled = false;

    let monitor = AdminResourceSpec::new("system.monitor", "system.monitor.access")
        .owner(MODULE_ID)
        .field(AdminFieldSpec::text("id").required().read_only())
        .field(AdminFieldSpec::json("metrics").read_only())
        .field(AdminFieldSpec::int("collected_at_unix").read_only());
    let mut monitor = monitor;
    monitor.views = system_views(&["id", "metrics", "collected_at_unix"], &[]);
    monitor.views.create.enabled = false;
    monitor.views.edit.enabled = false;

    #[cfg_attr(not(feature = "platform-console"), allow(unused_mut))]
    let mut resources = vec![
        users, roles, depts, dict_types, dict_items, sessions, login_logs, audit, monitor,
    ];
    #[cfg(feature = "platform-console")]
    {
        resources.push(tenant_audit_resource());
        resources.push(menu_audit_resource());
    }
    resources
}

/// Platform module: auth/org/menus/dicts/sessions/audit.
pub struct SystemModule;

/// Catalog / preflight descriptor (same body as [`Module::descriptor`]).
pub fn catalog_descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(MODULE_ID)
        .module_kind(forge_kernel::module::ModuleKind::Platform)
        .try_version(env!("CARGO_PKG_VERSION"))
        .expect("CARGO_PKG_VERSION must be valid semver")
        .provides("admin.system")
        .provides("menus")
        .provides("permissions")
}

pub fn build() -> ModuleResult<std::sync::Arc<dyn ContributedModule>> {
    Ok(std::sync::Arc::new(SystemModule))
}

fn permission_codes() -> Vec<&'static str> {
    system_permission_codes()
}

fn menu_seeds() -> Vec<MenuSeed> {
    default_menu_seeds()
}

/// System module menu seeds (coverage / CI companions).
pub fn system_menu_seeds() -> Vec<MenuSeed> {
    default_menu_seeds()
}

impl Module for SystemModule {
    fn descriptor(&self) -> ModuleDescriptor {
        catalog_descriptor()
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

/// Root Admin prefixes owned by the system module (hand routes + CRUD mounts).
///
/// Platform-console prefixes (`/admin/tenants`, `/admin/product-catalog` and
/// the `system.tenants` / `system.menus` CRUD mounts) are contributed
/// separately by [`console_route_prefixes`] so they are absent without
/// `platform-console`.
pub const ADMIN_ROUTE_PREFIXES: &[&str] = &[
    "/admin/dashboard",
    "/admin/depts",
    "/admin/dict-items",
    "/admin/dict-types",
    "/admin/login-logs",
    "/admin/permission-codes",
    "/admin/permission-tree",
    "/admin/roles",
    "/admin/security",
    "/admin/sessions",
    "/admin/system/monitor",
    "/admin/users",
    // Host-mounted AdminResource CRUD prefixes (`/admin/{resource.id}`).
    "/admin/system.users",
    "/admin/system.roles",
    "/admin/system.depts",
    "/admin/system.dict_types",
    "/admin/system.dict_items",
    "/admin/system.sessions",
    "/admin/system.login_logs",
    "/admin/system.audit",
    "/admin/system.monitor",
];

/// Platform-console Admin prefixes (empty without `platform-console`).
pub(crate) fn console_route_prefixes() -> &'static [&'static str] {
    #[cfg(feature = "platform-console")]
    {
        &[
            "/admin/tenants",
            "/admin/product-catalog",
            // Host-mounted AdminResource CRUD prefixes for the console resources.
            "/admin/system.tenants",
            "/admin/system.menus",
        ]
    }
    #[cfg(not(feature = "platform-console"))]
    {
        &[]
    }
}

impl ContributedModule for SystemModule {
    fn contribute(&self) -> ModuleResult<ModuleContributions> {
        use forge_admin_runtime::{
            AdminResourceContribution, AdminRouteScope, AdminRouteScopeContribution,
            MenuContribution, MigrationContribution, PermissionContribution,
        };

        let admin_prefixes: Vec<String> = ADMIN_ROUTE_PREFIXES
            .iter()
            .copied()
            .chain(console_route_prefixes().iter().copied())
            .map(str::to_string)
            .collect();

        // HTTP routers are mounted by the host after SystemState / SharedAdmin exist.
        Ok(ModuleContributions {
            migrations: MigrationContribution::from_fragments(
                MODULE_ID,
                crate::migration_fragments(),
            ),
            menus: MenuContribution::from_seeds(menu_seeds()),
            permissions: PermissionContribution::from_codes(permission_codes()),
            resources: AdminResourceContribution::from_resources(system_audit_resources()),
            application_surfaces: forge_admin_runtime::ApplicationSurfaceContribution {
                surfaces: vec![(MODULE_ID.into(), platform_application_surface())],
            },
            shell_packs: forge_admin_runtime::ShellPackContribution {
                packs: vec![
                    forge_admin_runtime::ShellPack {
                        id: "identity.staff".into(),
                        title: "组织与权限".into(),
                        title_i18n: i18n_map("组织与权限", "Organization & access"),
                        provider_id: MODULE_ID.into(),
                        menu_ids: vec![
                            "system.users".into(),
                            "system.roles".into(),
                            "system.depts".into(),
                        ],
                        route_prefixes: vec![
                            "/admin/users".into(),
                            "/admin/roles".into(),
                            "/admin/depts".into(),
                        ],
                        sort: 10,
                    },
                    forge_admin_runtime::ShellPack {
                        id: "dict.shared".into(),
                        title: "字典".into(),
                        title_i18n: i18n_map("字典", "Dictionaries"),
                        provider_id: MODULE_ID.into(),
                        menu_ids: vec!["system.dicts".into()],
                        route_prefixes: vec![
                            "/admin/dict-types".into(),
                            "/admin/dict-items".into(),
                        ],
                        sort: 20,
                    },
                ],
            },
            admin_route_scopes: AdminRouteScopeContribution {
                scopes: vec![AdminRouteScope {
                    owner_id: MODULE_ID.into(),
                    prefixes: admin_prefixes,
                }],
            },
            ..ModuleContributions::default()
        })
    }
}

/// Module-level migration fragments (uniform registry entry point).
pub fn migration_fragments() -> Vec<forge_admin_runtime::MigrationFragment> {
    // Frozen at the 2026-12-18 pre-release baseline reset: every schema change
    // up to 0009 lives in `0001_baseline.sql`, so the owner ships exactly one
    // schema baseline plus the orphan-membership data backfill (0008).
    enterprise_auth::migration_fragments()
}

#[cfg(test)]
mod navigation_tests {
    use super::*;

    #[test]
    fn console_route_prefixes_follow_platform_console_feature() {
        let prefixes = console_route_prefixes();
        #[cfg(feature = "platform-console")]
        {
            assert!(prefixes.contains(&"/admin/system.menus"));
            assert!(prefixes.contains(&"/admin/system.tenants"));
            assert!(prefixes.contains(&"/admin/product-catalog"));
            assert!(prefixes.contains(&"/admin/tenants"));
            assert!(control_shell_available());
        }
        #[cfg(not(feature = "platform-console"))]
        {
            assert!(prefixes.is_empty());
            assert!(!control_shell_available());
        }
    }

    #[test]
    fn product_navigation_uses_operator_domains() {
        let seeds = default_menu_seeds();
        // Product navigation = visible roots only. `profile` is a hidden page
        // route and `capabilities` a hidden grant parent; neither is a nav
        // domain.
        let top_level: Vec<_> = seeds
            .iter()
            .filter(|menu| menu.parent_id.is_none() && menu.visible)
            .map(|menu| menu.id.as_str())
            .collect();

        assert!(top_level.contains(&"dashboard"));
        assert!(top_level.contains(&"system"));
        assert!(top_level.contains(&"ops"));
        assert!(top_level.iter().all(|id| !id.starts_with("forge.app.")));
        assert!(seeds.iter().all(|menu| menu.id != "forge.app.platform"));
        let capabilities = seeds
            .iter()
            .find(|menu| menu.id == "capabilities")
            .expect("hidden capabilities group");
        assert_eq!(capabilities.menu_type, "dir");
        assert!(!capabilities.visible);
        let profile = seeds.iter().find(|menu| menu.id == "profile").unwrap();
        assert!(!profile.visible);
        let system = seeds.iter().find(|menu| menu.id == "system").unwrap();
        let ops = seeds.iter().find(|menu| menu.id == "ops").unwrap();
        assert!(seeds.iter().all(|menu| menu.id != "business"));
        assert_eq!(system.title_i18n["zh-CN"], "身份与权限");
        assert_eq!(ops.title_i18n["zh-CN"], "平台运维");
        assert_eq!(system.sort, 20);
    }

    #[cfg(feature = "platform-console")]
    #[test]
    fn platform_invite_button_is_control_under_base_users() {
        let seeds = default_menu_seeds();
        let invite = seeds
            .iter()
            .find(|menu| menu.id == "button:platform.users.invite")
            .expect("invite button seed");
        assert_eq!(invite.parent_id.as_deref(), Some("system.users"));
        assert_eq!(invite.surface, Some(MenuSurface::Control));
        assert_eq!(invite.permission.as_deref(), Some("platform.users.invite"));
        assert!(permission_codes().contains(&"platform.users.invite"));
    }
}
