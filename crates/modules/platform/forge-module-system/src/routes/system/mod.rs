//! System catalog routes: roles, menus, departments, and dictionaries.

use super::{
    page_records, require_any_perm, require_perm, SharedCatalog, SharedInvalidation,
    SharedPermissionCodes, SharedUsers,
};
use crate::authz_sync::{resync_menu_holders, resync_role_holders};
use crate::catalog::{
    DeptRecord, DictItemRecord, DictTypeRecord, MenuRecord, MenuWrite, RoleRecord,
};
use crate::menu_tree::{authorized_menu_tree, build_menu_tree};
use crate::menu_validate::{validate_menu, validate_menu_app_domain, validate_menu_delete};
use crate::role_model::{validate_role_grants, DataScope, RoleStatus};
use crate::tenant::{
    access_filter, actor_access, require_platform_admin, resolve_write_tenant, SharedTenantScope,
};
use axum::extract::{Path, Query, State};
use axum::Json;
use forge_admin_runtime::{append_audit, SharedAudit};
use forge_auth::CurrentUser;
use forge_web_axum::WebError;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use uuid::Uuid;

mod depts;
mod dicts;
mod menus;
pub(crate) mod roles;

pub(super) use depts::*;
pub(super) use dicts::*;
pub(super) use menus::*;
pub(super) use roles::*;

/// Machine-readable code for a department parent that does not exist or belongs
/// to another tenant (surfaced as a 400).
const DEPT_PARENT_INVALID: &str = "dept.parent.invalid";

//    roles

/// Server-side role shape rules (the same for create and update).
fn validate_role_shape(role: &RoleRecord) -> Result<(), String> {
    if role.name.trim().is_empty() {
        return Err("role.name.required".into());
    }
    if role.name.chars().count() > 64 {
        return Err("role.name.too_long".into());
    }
    if role.sort < 0 {
        return Err("role.sort.invalid".into());
    }
    if role.data_scope == DataScope::Custom && role.dept_ids.is_empty() {
        return Err("role.scope_depts.required".into());
    }
    if role.data_scope != DataScope::Custom && !role.dept_ids.is_empty() {
        return Err("role.scope_depts.unexpected".into());
    }
    Ok(())
}

/// Scope writes must name real departments and may not exceed the actor.

/// POST creates only: the client may not choose the id (that would let it
/// overwrite an existing role) and `system` / timestamps are server-owned.

//    menus

/// Full menu forest **including buttons**, for the role editor to grant nodes.

/// A menu node's `permission` is a *grant*: holder resync materializes it onto
/// every account holding a role that carries the node, outside
/// `validate_role_grants`. So a node may only publish a code from the catalog;
/// `*` is the `is_super_admin` flag only and is never spelled on a node.
#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
fn validate_menu_permission(menu: &MenuRecord, published: &[String]) -> Result<(), WebError> {
    let Some(code) = menu.permission.as_deref() else {
        return Ok(());
    };
    if code.trim() == "*" {
        return Err(WebError::BadRequest("menu.permission.invalid".into()));
    }
    if !published.iter().any(|p| p == code) {
        return Err(WebError::BadRequest(format!(
            "menu.permission.unknown:{code}"
        )));
    }
    Ok(())
}

#[cfg_attr(not(feature = "platform-console"), allow(dead_code))]
#[derive(Deserialize, Serialize)]
pub(super) struct ReorderMenus {
    pub parent_id: Option<String>,
    pub ordered_ids: Vec<String>,
}

//    depts
