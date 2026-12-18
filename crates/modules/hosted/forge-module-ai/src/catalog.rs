//! Menus, permissions, and Admin resource contributions for `forge.module.ai`.

use forge_admin_runtime::{
    button_seed, i18n_map, AdminActionSpec, AdminResourceSpec, MenuSeed,
    MenuSurface,
};

use crate::MODULE_ID;

pub(crate) fn permission_codes() -> Vec<&'static str> {
    vec![
        "ai.connection.read",
        "ai.connection.write",
        "ai.model.read",
        "ai.model.write",
        "ai.model.test",
        "ai.route.read",
        "ai.route.write",
        "ai.rate_limit.read",
        "ai.rate_limit.write",
        "ai.budget.read",
        "ai.budget.write",
        "ai.prompt.read",
        "ai.prompt.write",
        "ai.prompt.publish",
        "ai.invocation.read",
        "ai.usage.read",
        "ai.test",
    ]
}

pub(crate) fn menu_seeds() -> Vec<MenuSeed> {
    let owner = MODULE_ID;
    let mut menus = vec![
        MenuSeed {
            id: "system.infra.ai".into(),
            parent_id: Some("system.infra".into()),
            title: "大模型".into(),
            title_i18n: i18n_map("大模型", "AI models"),
            path: None,
            component_key: None,
            // Directories structure navigation only; codes ride on leaves/buttons.
            permission: None,
            menu_type: "dir".into(),
            surface: Some(MenuSurface::Control),
            sort: 6,
            owner_id: owner.into(),
            icon: Some("ri:robot-2-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.overview".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "概览".into(),
            title_i18n: i18n_map("概览", "Overview"),
            // Leaf path must not be a prefix of sibling routes — ProLayout
            // matches by prefix and would highlight Overview + e.g. Routes.
            path: Some("/system/infra/ai/overview".into()),
            component_key: Some("system.infra.ai.overview".into()),
            permission: Some("ai.connection.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:dashboard-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.connections".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "供应商连接".into(),
            title_i18n: i18n_map("供应商连接", "Connections"),
            path: Some("/system/infra/ai/connections".into()),
            component_key: Some("system.infra.ai.connections".into()),
            permission: Some("ai.connection.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 2,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.models".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "模型部署".into(),
            title_i18n: i18n_map("模型部署", "Models"),
            path: Some("/system/infra/ai/models".into()),
            component_key: Some("system.infra.ai.models".into()),
            permission: Some("ai.model.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 3,
            owner_id: owner.into(),
            icon: Some("ri:cpu-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.routes".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "用途路由".into(),
            title_i18n: i18n_map("用途路由", "Routes"),
            path: Some("/system/infra/ai/routes".into()),
            component_key: Some("system.infra.ai.routes".into()),
            permission: Some("ai.route.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 4,
            owner_id: owner.into(),
            icon: Some("ri:route-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.budgets".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "预算".into(),
            title_i18n: i18n_map("预算", "Budgets"),
            path: Some("/system/infra/ai/budgets".into()),
            component_key: Some("system.infra.ai.budgets".into()),
            permission: Some("ai.budget.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 5,
            owner_id: owner.into(),
            icon: Some("ri:wallet-3-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.prompts".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "提示词".into(),
            title_i18n: i18n_map("提示词", "Prompts"),
            path: Some("/system/infra/ai/prompts".into()),
            component_key: Some("system.infra.ai.prompts".into()),
            permission: Some("ai.prompt.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 6,
            owner_id: owner.into(),
            icon: Some("ri:file-text-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.invocations".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "调用记录".into(),
            title_i18n: i18n_map("调用记录", "Invocations"),
            path: Some("/system/infra/ai/invocations".into()),
            component_key: Some("system.infra.ai.invocations".into()),
            permission: Some("ai.invocation.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 7,
            owner_id: owner.into(),
            icon: Some("ri:history-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "system.infra.ai.usage".into(),
            parent_id: Some("system.infra.ai".into()),
            title: "用量成本".into(),
            title_i18n: i18n_map("用量成本", "Usage"),
            path: Some("/system/infra/ai/usage".into()),
            component_key: Some("system.infra.ai.usage".into()),
            permission: Some("ai.usage.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Control),
            sort: 8,
            owner_id: owner.into(),
            icon: Some("ri:bar-chart-2-line".into()),
            ..MenuSeed::default()
        },
        // Tenant business capability surface for provider connections. Reuses
        // the existing connections page component on a distinct business path;
        // deployment configuration stays on the control surface above.
        MenuSeed {
            id: "ops.ai".into(),
            parent_id: None,
            title: "业务 AI".into(),
            title_i18n: i18n_map("业务 AI", "Business AI"),
            path: None,
            component_key: None,
            permission: None,
            menu_type: "dir".into(),
            surface: Some(MenuSurface::Capability),
            sort: 48,
            owner_id: owner.into(),
            icon: Some("ri:robot-2-line".into()),
            ..MenuSeed::default()
        },
        MenuSeed {
            id: "ops.ai.connections".into(),
            parent_id: Some("ops.ai".into()),
            title: "供应商连接".into(),
            title_i18n: i18n_map("供应商连接", "Connections"),
            path: Some("/ops/ai/connections".into()),
            component_key: Some("system.infra.ai.connections".into()),
            permission: Some("ai.connection.read".into()),
            menu_type: "menu".into(),
            surface: Some(MenuSurface::Capability),
            sort: 1,
            owner_id: owner.into(),
            icon: Some("ri:links-line".into()),
            ..MenuSeed::default()
        },
    ];
    // Write / action codes ride on buttons so the role editor can grant them
    // independently of the read code carried by each page node.
    menus.push(button_seed(
        "system.infra.ai.connections",
        "ai.connection.write",
        "编辑供应商连接",
        "Update connection",
        1,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.connections",
        "ai.test",
        "测试供应商连接",
        "Test connection",
        2,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.models",
        "ai.model.write",
        "编辑模型部署",
        "Update model",
        1,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.models",
        "ai.model.test",
        "测试模型",
        "Test model",
        2,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.routes",
        "ai.route.write",
        "编辑用途路由",
        "Update route",
        1,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.prompts",
        "ai.prompt.write",
        "编辑提示词",
        "Update prompt",
        1,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.prompts",
        "ai.prompt.publish",
        "发布提示词",
        "Publish prompt",
        2,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai",
        "ai.rate_limit.read",
        "查看限流策略",
        "Read rate limits",
        8,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai",
        "ai.rate_limit.write",
        "编辑限流策略",
        "Update rate limits",
        9,
        owner,
        MenuSurface::Control,
    ));
    menus.push(button_seed(
        "system.infra.ai.budgets",
        "ai.budget.write",
        "编辑预算策略",
        "Update budgets",
        1,
        owner,
        MenuSurface::Control,
    ));
    menus
}

fn crud_resource(id: &str, access: &str, write: &str) -> AdminResourceSpec {
    AdminResourceSpec::new(id, access)
        .owner(MODULE_ID)
        .entries(["admin"])
        .require_audit()
        .action(AdminActionSpec::record("create").permission(write))
        .action(AdminActionSpec::record("read").permission(access))
        .action(AdminActionSpec::record("update").permission(write))
        .action(AdminActionSpec::record("delete").permission(write))
}

pub fn resource_definitions() -> Vec<AdminResourceSpec> {
    vec![
        crud_resource("ai_connection", "ai.connection.read", "ai.connection.write")
            .action(AdminActionSpec::record("test").permission("ai.test")),
        crud_resource("ai_model", "ai.model.read", "ai.model.write")
            .action(AdminActionSpec::record("test").permission("ai.model.test"))
            .action(AdminActionSpec::record("discover").permission("ai.model.write"))
            .action(AdminActionSpec::record("conformance").permission("ai.model.test")),
        crud_resource("ai_route", "ai.route.read", "ai.route.write")
            .action(AdminActionSpec::record("resolve").permission("ai.route.read")),
        crud_resource(
            "ai_rate_limit_policy",
            "ai.rate_limit.read",
            "ai.rate_limit.write",
        ),
        crud_resource("ai_budget_policy", "ai.budget.read", "ai.budget.write"),
        AdminResourceSpec::new("ai_prompt", "ai.prompt.read")
            .owner(MODULE_ID)
            .entries(["admin"])
            .require_audit()
            .action(AdminActionSpec::record("create").permission("ai.prompt.write"))
            .action(AdminActionSpec::record("read").permission("ai.prompt.read"))
            .action(AdminActionSpec::record("update").permission("ai.prompt.write"))
            .action(AdminActionSpec::record("publish").permission("ai.prompt.publish"))
            .action(AdminActionSpec::record("archive").permission("ai.prompt.write"))
            .action(AdminActionSpec::page("preview").permission("ai.prompt.read")),
        AdminResourceSpec::new("ai_invocation", "ai.invocation.read")
            .owner(MODULE_ID)
            .entries(["admin"])
            .action(AdminActionSpec::record("read").permission("ai.invocation.read"))
            .action(AdminActionSpec::page("list").permission("ai.invocation.read")),
        AdminResourceSpec::new("ai_usage", "ai.usage.read")
            .owner(MODULE_ID)
            .entries(["admin"])
            .action(AdminActionSpec::record("read").permission("ai.usage.read"))
            .action(AdminActionSpec::page("list").permission("ai.usage.read")),
    ]
}

/// Credential is intentionally absent from AdminResource CRUD.
pub fn credential_is_admin_resource(resources: &[AdminResourceSpec]) -> bool {
    resources
        .iter()
        .any(|r| r.id == "ai_credential" || r.id.contains("credential") || r.id == "ai.credential")
}

pub const MENU_COMPONENT_KEYS: &[&str] = &[
    "system.infra.ai.overview",
    "system.infra.ai.connections",
    "system.infra.ai.models",
    "system.infra.ai.routes",
    "system.infra.ai.budgets",
    "system.infra.ai.prompts",
    "system.infra.ai.invocations",
    "system.infra.ai.usage",
];
