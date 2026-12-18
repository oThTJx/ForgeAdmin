//! Postgres-backed [`CatalogStore`] (product persistence).
//!
//! `ensure_schema` is the test/bootstrap provisioning path; production schema
//! comes from the Module `schema-baseline` migration.
#![cfg(feature = "postgres")]

use crate::catalog::{
    CatalogFuture, CatalogResult, CatalogStore, MenuRecord, RoleRecord, RoleScope,
};
use crate::role_model::{permissions_from_roles, DataScope, RoleStatus};
use forge_data_postgres::PgDatabase;
use serde_json::{json, Value as JsonValue};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub mod pg_activation;
mod pg_config;
mod pg_dashboard;
mod pg_depts;
mod pg_dicts;
mod pg_entitlements;
mod pg_login_logs;
mod pg_memberships;
mod pg_menus;
mod pg_products;
mod pg_read_model;
mod pg_roles;
mod pg_scim;
mod pg_tenants;
mod pg_usage;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_tenants (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    description TEXT,
    created_at BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0,
    CONSTRAINT forge_tenants_status_check CHECK (status IN ('active', 'disabled', 'suspended', 'pending_deletion'))
);
CREATE TABLE IF NOT EXISTS forge_users (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    email TEXT,
    password TEXT NOT NULL,
    status INT NOT NULL,
    permissions JSONB NOT NULL,
    perm_version BIGINT NOT NULL,
    deleted BOOLEAN NOT NULL DEFAULT FALSE,
    attrs JSONB NOT NULL DEFAULT '{}'::jsonb,
    allowed_entries JSONB NOT NULL DEFAULT '[]'::jsonb,
    locale TEXT NOT NULL DEFAULT 'zh-CN',
    is_super_admin BOOLEAN NOT NULL DEFAULT FALSE,
    CONSTRAINT forge_users_username_key UNIQUE (username)
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_users_email_uniq
    ON forge_users (email) WHERE email IS NOT NULL;
CREATE TABLE IF NOT EXISTS forge_roles (
    id TEXT PRIMARY KEY,
    scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    system BOOLEAN NOT NULL DEFAULT FALSE,
    name TEXT NOT NULL,
    menu_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    remark TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    sort INT NOT NULL DEFAULT 0,
    data_scope TEXT NOT NULL DEFAULT 'self',
    dept_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    permission_codes JSONB NOT NULL DEFAULT '[]'::jsonb,
    created_at BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0,
    CONSTRAINT forge_roles_scope_check CHECK (scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_roles_scope_tenant_check CHECK (
        (scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (scope = 'deployment' AND tenant_id IS NULL)
    ),
    CONSTRAINT forge_roles_tenant_id_fkey FOREIGN KEY (tenant_id)
        REFERENCES forge_tenants(id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_roles_domain_name_key
    ON forge_roles (scope, tenant_id, name) NULLS NOT DISTINCT;
CREATE INDEX IF NOT EXISTS forge_roles_tenant_idx ON forge_roles(tenant_id);
CREATE INDEX IF NOT EXISTS forge_roles_menu_ids_gin ON forge_roles USING GIN (menu_ids);
CREATE TABLE IF NOT EXISTS forge_menus (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    title TEXT NOT NULL,
    title_i18n JSONB NOT NULL DEFAULT '{}'::jsonb,
    menu_type TEXT NOT NULL DEFAULT 'menu',
    surface TEXT NOT NULL DEFAULT 'control',
    path TEXT,
    component_key TEXT,
    permission TEXT,
    sort INT NOT NULL DEFAULT 0,
    visible BOOLEAN NOT NULL DEFAULT TRUE,
    owner_id TEXT,
    icon TEXT,
    redirect TEXT,
    active_path TEXT,
    link_url TEXT,
    iframe BOOLEAN NOT NULL DEFAULT FALSE,
    enabled BOOLEAN NOT NULL DEFAULT TRUE,
    keep_alive BOOLEAN NOT NULL DEFAULT TRUE,
    fixed_tab BOOLEAN NOT NULL DEFAULT FALSE,
    hide_tab BOOLEAN NOT NULL DEFAULT FALSE,
    always_show BOOLEAN NOT NULL DEFAULT TRUE,
    badge_dot BOOLEAN NOT NULL DEFAULT FALSE,
    badge_text TEXT,
    query_params JSONB NOT NULL DEFAULT '{}'::jsonb,
    description TEXT,
    admin_edited BOOLEAN NOT NULL DEFAULT FALSE,
    CONSTRAINT forge_menus_parent_not_self CHECK (parent_id IS NULL OR parent_id <> id),
    CONSTRAINT forge_menus_type_check CHECK (menu_type IN ('dir', 'menu', 'button', 'link')),
    CONSTRAINT forge_menus_surface_check CHECK (surface IN ('control', 'base', 'capability'))
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_menus_enabled_path_uidx
    ON forge_menus (path) WHERE enabled AND path IS NOT NULL;
CREATE TABLE IF NOT EXISTS forge_depts (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    name TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    CONSTRAINT forge_depts_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_depts_tenant_nonempty CHECK (tenant_id IS NULL OR tenant_id <> ''),
    CONSTRAINT forge_depts_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id IS NULL)
        OR (data_scope = 'tenant' AND tenant_id IS NOT NULL)
    ),
    CONSTRAINT forge_depts_tenant_id_fkey FOREIGN KEY (tenant_id)
        REFERENCES forge_tenants(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS forge_depts_tenant_idx ON forge_depts(tenant_id);
CREATE UNIQUE INDEX IF NOT EXISTS forge_depts_tenant_name_uidx
    ON forge_depts (tenant_id, name) WHERE data_scope = 'tenant';
CREATE UNIQUE INDEX IF NOT EXISTS forge_depts_deployment_name_uidx
    ON forge_depts (name) WHERE data_scope = 'deployment';
CREATE TABLE IF NOT EXISTS forge_tenant_product_instances (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    assigned_at_unix_ms BIGINT NOT NULL DEFAULT 0,
    updated_at_unix_ms BIGINT NOT NULL DEFAULT 0,
    CONSTRAINT forge_tenant_product_instances_tenant_nonempty CHECK (tenant_id <> ''),
    CONSTRAINT forge_tenant_product_instances_product_nonempty CHECK (product_id <> ''),
    CONSTRAINT forge_tenant_product_instances_status_check CHECK (
        status IN ('active', 'disabled', 'uninstalled')
    ),
    CONSTRAINT forge_tenant_product_instances_tenant_product_key UNIQUE (tenant_id, product_id)
);
CREATE INDEX IF NOT EXISTS forge_tenant_product_instances_tenant_idx
    ON forge_tenant_product_instances (tenant_id, status);
CREATE TABLE IF NOT EXISTS forge_products (
    id TEXT PRIMARY KEY,
    title TEXT NOT NULL,
    title_i18n JSONB NOT NULL DEFAULT '{}'::jsonb,
    icon TEXT,
    sort INT NOT NULL DEFAULT 0,
    home_path TEXT NOT NULL DEFAULT '',
    created_at BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS forge_product_capability_menus (
    product_id TEXT NOT NULL,
    menu_id TEXT NOT NULL,
    CONSTRAINT forge_product_capability_menus_pkey PRIMARY KEY (product_id, menu_id),
    CONSTRAINT forge_product_capability_menus_fk FOREIGN KEY (product_id)
        REFERENCES forge_products(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS forge_product_apps (
    product_id TEXT NOT NULL,
    app_key TEXT NOT NULL,
    CONSTRAINT forge_product_apps_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_apps_fk FOREIGN KEY (product_id)
        REFERENCES forge_products(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS forge_product_includes (
    product_id TEXT NOT NULL,
    app_key TEXT NOT NULL,
    disabled JSONB NOT NULL DEFAULT '[]'::jsonb,
    CONSTRAINT forge_product_includes_pkey PRIMARY KEY (product_id, app_key),
    CONSTRAINT forge_product_includes_fk FOREIGN KEY (product_id)
        REFERENCES forge_products(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS forge_product_features (
    product_id TEXT NOT NULL,
    feature_id TEXT NOT NULL,
    CONSTRAINT forge_product_features_pkey PRIMARY KEY (product_id, feature_id),
    CONSTRAINT forge_product_features_fk FOREIGN KEY (product_id)
        REFERENCES forge_products(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS forge_product_catalog_version (
    id INTEGER PRIMARY KEY,
    version BIGINT NOT NULL DEFAULT 1,
    CONSTRAINT forge_product_catalog_version_singleton CHECK (id = 1)
);
INSERT INTO forge_product_catalog_version (id, version)
VALUES (1, 1) ON CONFLICT (id) DO NOTHING;
CREATE TABLE IF NOT EXISTS forge_dict_types (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    name TEXT NOT NULL,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    CONSTRAINT forge_dict_types_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_dict_types_tenant_nonempty CHECK (tenant_id IS NULL OR tenant_id <> ''),
    CONSTRAINT forge_dict_types_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id IS NULL)
        OR (data_scope = 'tenant' AND tenant_id IS NOT NULL)
    ),
    CONSTRAINT forge_dict_types_tenant_id_fkey FOREIGN KEY (tenant_id)
        REFERENCES forge_tenants(id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_dict_types_tenant_code_uidx
    ON forge_dict_types (tenant_id, code) WHERE data_scope = 'tenant';
CREATE UNIQUE INDEX IF NOT EXISTS forge_dict_types_deployment_code_uidx
    ON forge_dict_types (code) WHERE data_scope = 'deployment';
CREATE TABLE IF NOT EXISTS forge_dict_items (
    id TEXT PRIMARY KEY,
    type_code TEXT NOT NULL,
    label TEXT NOT NULL,
    label_i18n JSONB NOT NULL DEFAULT '{}'::jsonb,
    value TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    CONSTRAINT forge_dict_items_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_dict_items_tenant_nonempty CHECK (tenant_id IS NULL OR tenant_id <> ''),
    CONSTRAINT forge_dict_items_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id IS NULL)
        OR (data_scope = 'tenant' AND tenant_id IS NOT NULL)
    ),
    CONSTRAINT forge_dict_items_tenant_id_fkey FOREIGN KEY (tenant_id)
        REFERENCES forge_tenants(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS forge_dict_items_type_idx ON forge_dict_items(type_code);
CREATE UNIQUE INDEX IF NOT EXISTS forge_dict_items_tenant_value_uidx
    ON forge_dict_items (tenant_id, type_code, value) WHERE data_scope = 'tenant';
CREATE UNIQUE INDEX IF NOT EXISTS forge_dict_items_deployment_value_uidx
    ON forge_dict_items (type_code, value) WHERE data_scope = 'deployment';
CREATE TABLE IF NOT EXISTS forge_login_logs (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    user_id TEXT,
    success BOOLEAN NOT NULL,
    message TEXT NOT NULL,
    at_unix BIGINT NOT NULL,
    entry TEXT,
    data_scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    attempted_tenant_id TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT forge_login_logs_data_scope_check CHECK (data_scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_login_logs_tenant_nonempty CHECK (tenant_id IS NULL OR tenant_id <> ''),
    CONSTRAINT forge_login_logs_attempted_tenant_nonempty CHECK (
        attempted_tenant_id IS NULL OR attempted_tenant_id <> ''
    ),
    CONSTRAINT forge_login_logs_scope_tenant_ck CHECK (
        (data_scope = 'deployment' AND tenant_id IS NULL)
        OR (data_scope = 'tenant' AND tenant_id IS NOT NULL)
    )
);
CREATE INDEX IF NOT EXISTS forge_login_logs_created_idx ON forge_login_logs(created_at DESC);
CREATE TABLE IF NOT EXISTS forge_user_tenants (
    user_id TEXT NOT NULL,
    scope TEXT NOT NULL DEFAULT 'tenant',
    tenant_id TEXT,
    role_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    dept_id TEXT,
    permissions JSONB NOT NULL DEFAULT '[]'::jsonb,
    status TEXT NOT NULL DEFAULT 'active',
    created_at_unix_ms BIGINT NOT NULL,
    CONSTRAINT forge_user_tenants_status_check CHECK (status IN ('active', 'disabled')),
    CONSTRAINT forge_user_tenants_scope_check CHECK (scope IN ('deployment', 'tenant')),
    CONSTRAINT forge_user_tenants_scope_tenant_check CHECK (
        (scope = 'tenant' AND tenant_id IS NOT NULL AND tenant_id <> '')
        OR (scope = 'deployment' AND tenant_id IS NULL)
    ),
    CONSTRAINT forge_user_tenants_user_id_fkey FOREIGN KEY (user_id)
        REFERENCES forge_users(id) ON DELETE CASCADE,
    CONSTRAINT forge_user_tenants_tenant_id_fkey FOREIGN KEY (tenant_id)
        REFERENCES forge_tenants(id) ON DELETE CASCADE
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_user_tenants_domain_key
    ON forge_user_tenants (user_id, scope, tenant_id) NULLS NOT DISTINCT;
CREATE INDEX IF NOT EXISTS forge_user_tenants_tenant_idx ON forge_user_tenants(tenant_id);
CREATE TABLE IF NOT EXISTS forge_saved_views (
    id TEXT PRIMARY KEY,
    tenant_id TEXT NOT NULL,
    resource_id TEXT NOT NULL,
    name TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    visibility TEXT NOT NULL,
    columns JSONB NOT NULL DEFAULT '[]'::jsonb,
    filters JSONB NOT NULL DEFAULT 'null'::jsonb,
    sort JSONB NOT NULL DEFAULT '[]'::jsonb,
    schema_version INT NOT NULL,
    created_at_unix BIGINT NOT NULL,
    updated_at_unix BIGINT NOT NULL,
    CONSTRAINT forge_saved_views_tenant_nonempty CHECK (tenant_id <> '')
);
CREATE INDEX IF NOT EXISTS forge_saved_views_resource_idx
    ON forge_saved_views(resource_id, name);
"#;

#[derive(Clone)]
pub struct PgCatalog {
    db: PgDatabase,
    config_revision: Arc<AtomicU64>,
}

impl PgCatalog {
    pub fn new(db: PgDatabase) -> Self {
        Self {
            db,
            config_revision: Arc::new(AtomicU64::new(0)),
        }
    }

    pub async fn ensure_schema(&self) -> CatalogResult<()> {
        sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
            .execute(self.db.pool())
            .await
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn map(err: sqlx::Error) -> String {
    err.to_string()
}

const MENU_COLUMNS: &str =
    "id, parent_id, title, title_i18n, menu_type, surface, path, component_key,
    permission, icon, redirect, active_path, link_url, iframe, enabled, visible, keep_alive,
    fixed_tab, hide_tab, always_show, badge_dot, badge_text, query_params, description, sort,
    owner_id, admin_edited";

const ROLE_COLUMNS: &str = "id, scope, tenant_id, system, name,
    menu_ids, permission_codes, remark, status, sort, data_scope, dept_ids, created_at, updated_at";

const MEMBERSHIP_COLUMNS: &str =
    "user_id, scope, tenant_id, role_ids, dept_id, permissions, status, created_at_unix_ms";

fn catalog_db(err: sqlx::Error) -> String {
    err.to_string()
}

fn role_from_row(row: &sqlx::postgres::PgRow) -> CatalogResult<RoleRecord> {
    use sqlx::Row;
    let menu_ids: JsonValue = row.try_get("menu_ids").map_err(map)?;
    let permission_codes: JsonValue = row.try_get("permission_codes").map_err(map)?;
    let dept_ids: JsonValue = row.try_get("dept_ids").map_err(map)?;
    let status_raw: String = row.try_get("status").map_err(map)?;
    let scope_raw: String = row.try_get("data_scope").map_err(map)?;
    let domain_raw: String = row.try_get("scope").map_err(map)?;
    Ok(RoleRecord {
        id: row.try_get("id").map_err(map)?,
        scope: RoleScope::parse_or_tenant(&domain_raw),
        tenant_id: row.try_get("tenant_id").map_err(map)?,
        system: row.try_get("system").map_err(map)?,
        name: row.try_get("name").map_err(map)?,
        menu_ids: serde_json::from_value(menu_ids).unwrap_or_default(),
        permission_codes: serde_json::from_value(permission_codes).unwrap_or_default(),
        remark: row.try_get("remark").map_err(map)?,
        // Read-side parsing fails closed: an unrecognised scope is `self`, and
        // an unrecognised status is `disabled` (never silently active).
        data_scope: DataScope::parse_or_self(&scope_raw),
        dept_ids: serde_json::from_value(dept_ids).unwrap_or_default(),
        status: RoleStatus::parse_or_disabled(&status_raw),
        sort: row.try_get("sort").map_err(map)?,
        created_at: row.try_get::<i64, _>("created_at").map_err(map)? as u64,
        updated_at: row.try_get::<i64, _>("updated_at").map_err(map)? as u64,
    })
}

fn menu_from_row(row: &sqlx::postgres::PgRow) -> CatalogResult<MenuRecord> {
    use sqlx::Row;
    let title_i18n: JsonValue = row.try_get("title_i18n").map_err(map)?;
    let query_params: JsonValue = row.try_get("query_params").map_err(map)?;
    Ok(MenuRecord {
        id: row.try_get("id").map_err(map)?,
        parent_id: row.try_get("parent_id").map_err(map)?,
        title: row.try_get("title").map_err(map)?,
        title_i18n: serde_json::from_value(title_i18n).unwrap_or_default(),
        menu_type: row.try_get("menu_type").map_err(map)?,
        surface: row
            .try_get::<Option<String>, _>("surface")
            .ok()
            .flatten()
            .as_deref()
            .map(forge_admin_runtime::MenuSurface::parse_or_control)
            .unwrap_or_default(),
        path: row.try_get("path").map_err(map)?,
        component_key: row.try_get("component_key").map_err(map)?,
        permission: row.try_get("permission").map_err(map)?,
        icon: row.try_get("icon").map_err(map)?,
        redirect: row.try_get("redirect").map_err(map)?,
        active_path: row.try_get("active_path").map_err(map)?,
        link_url: row.try_get("link_url").map_err(map)?,
        iframe: row.try_get("iframe").map_err(map)?,
        enabled: row.try_get("enabled").map_err(map)?,
        visible: row.try_get("visible").map_err(map)?,
        keep_alive: row.try_get("keep_alive").map_err(map)?,
        fixed_tab: row.try_get("fixed_tab").map_err(map)?,
        hide_tab: row.try_get("hide_tab").map_err(map)?,
        always_show: row.try_get("always_show").map_err(map)?,
        badge_dot: row.try_get("badge_dot").map_err(map)?,
        badge_text: row.try_get("badge_text").map_err(map)?,
        query_params: serde_json::from_value(query_params).unwrap_or_default(),
        description: row.try_get("description").map_err(map)?,
        sort: row.try_get("sort").map_err(map)?,
        owner_id: row.try_get("owner_id").map_err(map)?,
        admin_edited: row.try_get("admin_edited").map_err(map)?,
    })
}

impl CatalogStore for PgCatalog {}

#[cfg(test)]
mod tests {
    use super::{MENU_COLUMNS, ROLE_COLUMNS, SCHEMA_SQL};

    fn table_block(table: &str) -> &'static str {
        let start = SCHEMA_SQL
            .find(&format!("CREATE TABLE IF NOT EXISTS {table} ("))
            .unwrap_or_else(|| panic!("SCHEMA_SQL lacks `{table}`"));
        let end = SCHEMA_SQL[start..]
            .find("\n);")
            .map(|offset| start + offset)
            .unwrap_or(SCHEMA_SQL.len());
        &SCHEMA_SQL[start..end]
    }

    #[test]
    fn schema_sql_matches_the_reset_baseline() {
        let products = table_block("forge_products");
        for column in ["icon TEXT", "sort INT", "home_path TEXT"] {
            assert!(
                products.contains(column),
                "runtime SCHEMA_SQL must declare `forge_products.{column}`"
            );
        }
        assert!(!products.contains("menu_mode"));
        assert!(!SCHEMA_SQL.contains("forge_product_menu_scope"));
        table_block("forge_product_capability_menus");
        let roles = table_block("forge_roles");
        assert!(!roles.contains("product_id"));
        let menus = table_block("forge_menus");
        assert!(menus.contains("surface TEXT NOT NULL"));
        let depts = table_block("forge_depts");
        assert!(depts.contains("data_scope TEXT NOT NULL"));
        assert!(depts.contains("tenant_id TEXT"));
        for table in ["forge_dict_types", "forge_dict_items"] {
            let block = table_block(table);
            assert!(block.contains("data_scope TEXT NOT NULL"));
            assert!(block.contains("tenant_id TEXT"));
        }
    }

    #[test]
    fn runtime_select_columns_match_the_reset_baseline() {
        assert!(MENU_COLUMNS.contains("surface"));
        assert!(!ROLE_COLUMNS.contains("product_id"));
    }

    #[test]
    fn schema_sql_carries_the_login_log_tenant_columns() {
        let logs = table_block("forge_login_logs");
        assert!(logs.contains("data_scope TEXT NOT NULL"));
        assert!(logs.contains("tenant_id TEXT"));
        assert!(logs.contains("attempted_tenant_id TEXT"));
        assert!(logs.contains("forge_login_logs_tenant_nonempty"));
        assert!(logs.contains("forge_login_logs_attempted_tenant_nonempty"));
    }
}
