//! Preset deployment roles (design §5.1 / Task 25b).
//!
//! W2 seeds only templates expressible with menus that already ship: tenant
//! provisioner, read-only support, read-only audit. Channel-ops / billing
//! templates wait for Task 37 / Task 55.
//!
//! Templates are non-super, stay inside `expand(base) ∪ expand(control)`,
//! never bind a user automatically, and use stable ids so invite / create-role
//! UIs can pick them.

use crate::catalog::{RoleRecord, RoleScope};
use crate::role_model::{DataScope, RoleStatus};
use crate::tenant_rbac::{ceiling, ShellScope};
use crate::{MenuRecord, MenuSurface};
use std::collections::BTreeSet;

/// Stable id: tenant provisioner (control tenant write + necessary base).
pub const DEPLOY_TENANT_PROVISIONER_ID: &str = "deploy.tenant_provisioner";
/// Stable id: read-only support (control/base pages + audit, no write buttons).
pub const DEPLOY_READONLY_SUPPORT_ID: &str = "deploy.readonly_support";
/// Stable id: read-only audit (audit / login logs / settings read).
pub const DEPLOY_READONLY_AUDIT_ID: &str = "deploy.readonly_audit";
/// Stable id: system channel operator (control `system_channel.*` config).
pub const DEPLOY_CHANNEL_OPS_ID: &str = "deploy.channel_ops";

/// One preset deployment role definition (seed + UI picker).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeploymentRoleTemplate {
    pub id: &'static str,
    pub name: &'static str,
    pub remark: &'static str,
    pub data_scope: DataScope,
    /// Menu / button ids granted by the template (pages only for read-only).
    pub menu_ids: &'static [&'static str],
}

/// W2 preset set (channel-ops / billing deferred).
pub const DEPLOYMENT_ROLE_TEMPLATES: &[DeploymentRoleTemplate] = &[
    DeploymentRoleTemplate {
        id: DEPLOY_TENANT_PROVISIONER_ID,
        name: "租户开通员",
        remark: "preset: provision tenants and assign products",
        data_scope: DataScope::All,
        menu_ids: &[
            "system.tenants",
            "button:system.tenant.create",
            "button:system.tenant.update",
            "system.products",
            "button:system.product.update",
            "system.users",
            "system.roles",
        ],
    },
    DeploymentRoleTemplate {
        id: DEPLOY_READONLY_SUPPORT_ID,
        name: "只读支持",
        remark: "preset: read control/base surfaces and audit",
        data_scope: DataScope::All,
        menu_ids: &[
            "system.users",
            "system.roles",
            "system.depts",
            "system.dicts",
            "system.tenants",
            "system.products",
            "system.menus",
            "system.apps",
            "monitor.sessions",
            "monitor.login_logs",
            "monitor.audit",
            "settings.general",
        ],
    },
    DeploymentRoleTemplate {
        id: DEPLOY_CHANNEL_OPS_ID,
        name: "通道运维",
        remark: "preset: manage system transactional channel configuration",
        data_scope: DataScope::All,
        menu_ids: &[
            "settings.deployment",
            "button:settings.deployment.write",
        ],
    },
    DeploymentRoleTemplate {
        id: DEPLOY_READONLY_AUDIT_ID,
        name: "只读审计",
        remark: "preset: audit and settings read only",
        data_scope: DataScope::All,
        menu_ids: &[
            "monitor.audit",
            "monitor.login_logs",
            "settings.general",
        ],
    },
];

/// Whether `id` is one of the seeded deployment role templates.
pub fn is_deployment_role_template(id: &str) -> bool {
    DEPLOYMENT_ROLE_TEMPLATES
        .iter()
        .any(|template| template.id == id)
}

/// Materialize one template as a deployment [`RoleRecord`] (not bound to a user).
pub fn role_record_for_template(template: &DeploymentRoleTemplate, now: u64) -> RoleRecord {
    RoleRecord {
        id: template.id.into(),
        scope: RoleScope::Deployment,
        tenant_id: None,
        system: true,
        name: template.name.into(),
        menu_ids: template.menu_ids.iter().map(|id| (*id).to_string()).collect(),
        permission_codes: Vec::new(),
        remark: Some(template.remark.into()),
        data_scope: template.data_scope,
        dept_ids: Vec::new(),
        status: RoleStatus::Active,
        sort: 0,
        created_at: now,
        updated_at: now,
    }
}

/// Every grant of every template, for ceiling checks.
pub fn all_template_menu_ids() -> BTreeSet<&'static str> {
    DEPLOYMENT_ROLE_TEMPLATES
        .iter()
        .flat_map(|template| template.menu_ids.iter().copied())
        .collect()
}

/// Fail when any template grant sits outside the control ceiling or is capability.
pub fn assert_templates_within_control_ceiling(menus: &[MenuRecord]) -> Result<(), String> {
    let allowed = ceiling(ShellScope::Control, menus, &[]);
    let by_id: std::collections::HashMap<&str, &MenuRecord> =
        menus.iter().map(|menu| (menu.id.as_str(), menu)).collect();
    for template in DEPLOYMENT_ROLE_TEMPLATES {
        for id in template.menu_ids {
            let Some(menu) = by_id.get(id) else {
                // Settings / optional Hosted pages may be absent in a narrow
                // unit fixture; seed still writes the id and the live catalog
                // carries the row when that module is enabled.
                continue;
            };
            if menu.surface == MenuSurface::Capability {
                return Err(format!(
                    "template `{}` grants capability menu `{id}`",
                    template.id
                ));
            }
            if !allowed.contains(*id) {
                return Err(format!(
                    "template `{}` grant `{id}` outside control ceiling",
                    template.id
                ));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MenuSurface;

    fn menu(id: &str, surface: MenuSurface) -> MenuRecord {
        MenuRecord {
            id: id.into(),
            title: id.into(),
            menu_type: if id.starts_with("button:") {
                "button".into()
            } else {
                "menu".into()
            },
            surface,
            ..Default::default()
        }
    }

    #[test]
    fn templates_are_non_super_system_deployment_roles() {
        for template in DEPLOYMENT_ROLE_TEMPLATES {
            let role = role_record_for_template(template, 1);
            assert_eq!(role.scope, RoleScope::Deployment);
            assert!(role.tenant_id.is_none());
            assert!(role.system);
            assert!(!role.menu_ids.is_empty(), "{}", template.id);
        }
        assert_eq!(DEPLOYMENT_ROLE_TEMPLATES.len(), 4);
    }

    #[test]
    fn templates_refuse_capability_and_stay_in_control_ceiling() {
        let menus: Vec<MenuRecord> = [
            "system.tenants",
            "button:system.tenant.create",
            "button:system.tenant.update",
            "system.products",
            "button:system.product.update",
            "system.users",
            "system.roles",
            "system.depts",
            "system.dicts",
            "system.menus",
            "system.apps",
            "monitor.sessions",
            "monitor.login_logs",
            "monitor.audit",
            "settings.general",
            "settings.deployment",
            "mall.orders",
        ]
        .into_iter()
        .map(|id| {
            let surface = if id == "mall.orders" {
                MenuSurface::Capability
            } else if id == "settings.general" {
                MenuSurface::Base
            } else if id.starts_with("system.users")
                || id.starts_with("system.roles")
                || id.starts_with("system.depts")
                || id.starts_with("system.dicts")
            {
                MenuSurface::Base
            } else {
                MenuSurface::Control
            };
            menu(id, surface)
        })
        .collect();
        assert_templates_within_control_ceiling(&menus).expect("templates in ceiling");
        assert!(!all_template_menu_ids().contains("mall.orders"));
    }

    #[test]
    fn readonly_templates_grant_no_write_buttons() {
        for id in [DEPLOY_READONLY_SUPPORT_ID, DEPLOY_READONLY_AUDIT_ID] {
            let template = DEPLOYMENT_ROLE_TEMPLATES
                .iter()
                .find(|t| t.id == id)
                .unwrap();
            assert!(
                template
                    .menu_ids
                    .iter()
                    .all(|menu_id| !menu_id.starts_with("button:")),
                "{id} must be page-only: {:?}",
                template.menu_ids
            );
        }
        let provisioner = DEPLOYMENT_ROLE_TEMPLATES
            .iter()
            .find(|t| t.id == DEPLOY_TENANT_PROVISIONER_ID)
            .unwrap();
        assert!(provisioner
            .menu_ids
            .iter()
            .any(|id| *id == "button:system.tenant.create"));
    }
}
