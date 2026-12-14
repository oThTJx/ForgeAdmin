//! Postgres-backed [`CatalogStore`] (product persistence).
//!
//! `ensure_schema` is the test/bootstrap provisioning path; production schema
//! comes from the Module `schema-baseline` migration.
#![cfg(feature = "postgres")]

use crate::catalog::{
    CatalogFuture, CatalogResult, CatalogStore, DeptRecord, DictItemRecord, DictTypeRecord,
    LoginLogRecord, MenuRecord, MenuSeedSyncReport, ParamRecord, RoleRecord, TenantRecord,
    TenantStatus, UserProfileExtra,
};
use crate::role_model::{permissions_from_roles, DataScope, RoleStatus};
use forge_data_postgres::PgDatabase;
use serde_json::{json, Value as JsonValue};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

pub const SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS forge_roles (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    menu_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    remark TEXT,
    status TEXT NOT NULL DEFAULT 'active',
    sort INT NOT NULL DEFAULT 0,
    data_scope TEXT NOT NULL DEFAULT 'self',
    dept_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    builtin BOOLEAN NOT NULL DEFAULT FALSE,
    created_at BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS forge_roles_menu_ids_gin ON forge_roles USING GIN (menu_ids);
CREATE TABLE IF NOT EXISTS forge_menus (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    title TEXT NOT NULL,
    title_i18n JSONB NOT NULL DEFAULT '{}'::jsonb,
    path TEXT,
    component_key TEXT,
    permission TEXT,
    menu_type TEXT NOT NULL DEFAULT 'menu',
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
    CONSTRAINT forge_menus_type_check CHECK (menu_type IN ('dir', 'menu', 'button', 'link'))
);
CREATE UNIQUE INDEX IF NOT EXISTS forge_menus_enabled_path_uidx
    ON forge_menus (path) WHERE enabled AND path IS NOT NULL;
CREATE TABLE IF NOT EXISTS forge_depts (
    id TEXT PRIMARY KEY,
    parent_id TEXT,
    name TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0,
    status TEXT NOT NULL DEFAULT 'active',
    tenant_id TEXT
);
CREATE INDEX IF NOT EXISTS forge_depts_tenant_idx ON forge_depts(tenant_id);
CREATE TABLE IF NOT EXISTS forge_tenants (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'active',
    description TEXT,
    created_at BIGINT NOT NULL DEFAULT 0,
    updated_at BIGINT NOT NULL DEFAULT 0,
    CONSTRAINT forge_tenants_status_check CHECK (status IN ('active', 'disabled'))
);
CREATE TABLE IF NOT EXISTS forge_dict_types (
    id TEXT PRIMARY KEY,
    code TEXT NOT NULL,
    name TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS forge_dict_items (
    id TEXT PRIMARY KEY,
    type_code TEXT NOT NULL,
    label TEXT NOT NULL,
    label_i18n JSONB NOT NULL DEFAULT '{}'::jsonb,
    value TEXT NOT NULL,
    sort INT NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS forge_dict_items_type_idx ON forge_dict_items(type_code);
CREATE TABLE IF NOT EXISTS forge_params (
    id TEXT PRIMARY KEY,
    param_key TEXT NOT NULL,
    param_value TEXT NOT NULL,
    remark TEXT
);
CREATE TABLE IF NOT EXISTS forge_login_logs (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL,
    user_id TEXT,
    success BOOLEAN NOT NULL,
    message TEXT NOT NULL,
    at_unix BIGINT NOT NULL,
    entry TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS forge_login_logs_created_idx ON forge_login_logs(created_at DESC);
CREATE TABLE IF NOT EXISTS forge_user_extras (
    user_id TEXT PRIMARY KEY,
    role_ids JSONB NOT NULL DEFAULT '[]'::jsonb,
    dept_id TEXT
);
CREATE TABLE IF NOT EXISTS forge_saved_views (
    id TEXT PRIMARY KEY,
    resource_id TEXT NOT NULL,
    name TEXT NOT NULL,
    owner_user_id TEXT NOT NULL,
    visibility TEXT NOT NULL,
    columns JSONB NOT NULL DEFAULT '[]'::jsonb,
    filters JSONB NOT NULL DEFAULT 'null'::jsonb,
    sort JSONB NOT NULL DEFAULT '[]'::jsonb,
    schema_version INT NOT NULL,
    created_at_unix BIGINT NOT NULL,
    updated_at_unix BIGINT NOT NULL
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

const MENU_COLUMNS: &str = "id, parent_id, title, title_i18n, menu_type, path, component_key,
    permission, icon, redirect, active_path, link_url, iframe, enabled, visible, keep_alive,
    fixed_tab, hide_tab, always_show, badge_dot, badge_text, query_params, description, sort,
    owner_id, admin_edited";

const ROLE_COLUMNS: &str = "id, name, menu_ids, remark, status, sort, data_scope, dept_ids,
    builtin, created_at, updated_at";

fn catalog_db(err: sqlx::Error) -> String {
    err.to_string()
}

fn role_from_row(row: &sqlx::postgres::PgRow) -> CatalogResult<RoleRecord> {
    use sqlx::Row;
    let menu_ids: JsonValue = row.try_get("menu_ids").map_err(map)?;
    let dept_ids: JsonValue = row.try_get("dept_ids").map_err(map)?;
    let status_raw: String = row.try_get("status").map_err(map)?;
    let scope_raw: String = row.try_get("data_scope").map_err(map)?;
    Ok(RoleRecord {
        id: row.try_get("id").map_err(map)?,
        name: row.try_get("name").map_err(map)?,
        menu_ids: serde_json::from_value(menu_ids).unwrap_or_default(),
        remark: row.try_get("remark").map_err(map)?,
        // Read-side parsing fails closed: an unrecognised scope is `self`, and
        // an unrecognised status is `disabled` (never silently active).
        data_scope: DataScope::parse_or_self(&scope_raw),
        dept_ids: serde_json::from_value(dept_ids).unwrap_or_default(),
        status: RoleStatus::parse_or_disabled(&status_raw),
        sort: row.try_get("sort").map_err(map)?,
        builtin: row.try_get("builtin").map_err(map)?,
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

impl CatalogStore for PgCatalog {
    fn list_roles(&self) -> CatalogFuture<'_, Vec<RoleRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles ORDER BY name"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(role_from_row).collect()
        })
    }

    fn get_role(&self, id: String) -> CatalogFuture<'_, Option<RoleRecord>> {
        Box::pin(async move {
            let row = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles WHERE id = $1"
            )))
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.as_ref().map(role_from_row).transpose()
        })
    }

    fn save_role(&self, role: RoleRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_roles
                    (id, name, menu_ids, remark, status, sort, data_scope, dept_ids, builtin,
                     created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)
                 ON CONFLICT (id) DO UPDATE SET
                    name = EXCLUDED.name,
                    menu_ids = EXCLUDED.menu_ids,
                    remark = EXCLUDED.remark,
                    status = EXCLUDED.status,
                    sort = EXCLUDED.sort,
                    data_scope = EXCLUDED.data_scope,
                    dept_ids = EXCLUDED.dept_ids,
                    builtin = EXCLUDED.builtin,
                    updated_at = EXCLUDED.updated_at",
            )
            .bind(&role.id)
            .bind(&role.name)
            .bind(json!(role.menu_ids))
            .bind(&role.remark)
            .bind(role.status.as_str())
            .bind(role.sort)
            .bind(role.data_scope.as_str())
            .bind(json!(role.dept_ids))
            .bind(role.builtin)
            .bind(role.created_at as i64)
            .bind(role.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn delete_role(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_roles WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            Ok(())
        })
    }

    fn roles_for_menu(&self, menu_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            let rows = sqlx::query_scalar::<_, String>(
                "SELECT id FROM forge_roles WHERE menu_ids @> to_jsonb($1::text) ORDER BY id",
            )
            .bind(&menu_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows)
        })
    }

    fn remove_dept_from_roles(&self, dept_id: String) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            // `WITH ORDINALITY` + `ORDER BY ord` keeps the surviving dept ids in
            // their stored order, matching the in-memory implementation (a plain
            // `jsonb_agg` would return them in scan order).
            let rows = sqlx::query_scalar::<_, String>(
                "UPDATE forge_roles
                 SET dept_ids = COALESCE((
                       SELECT jsonb_agg(elem ORDER BY ord)
                       FROM jsonb_array_elements_text(dept_ids) WITH ORDINALITY AS t(elem, ord)
                       WHERE elem <> $1
                     ), '[]'::jsonb),
                     updated_at = EXTRACT(EPOCH FROM NOW())::BIGINT
                 WHERE dept_ids @> to_jsonb($1::text)
                 RETURNING id",
            )
            .bind(&dept_id)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut ids = rows;
            ids.sort();
            Ok(ids)
        })
    }

    fn list_menus(&self) -> CatalogFuture<'_, Vec<MenuRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {MENU_COLUMNS} FROM forge_menus ORDER BY sort, id"
            )))
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            rows.iter().map(menu_from_row).collect()
        })
    }

    fn get_menu(&self, id: String) -> CatalogFuture<'_, Option<MenuRecord>> {
        Box::pin(async move {
            let row = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {MENU_COLUMNS} FROM forge_menus WHERE id = $1"
            )))
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            row.as_ref().map(menu_from_row).transpose()
        })
    }

    fn save_menu(&self, menu: MenuRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            let existing_owner: Option<Option<String>> =
                sqlx::query_scalar("SELECT owner_id FROM forge_menus WHERE id = $1")
                    .bind(&menu.id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(map)?;
            let owner_id = existing_owner.flatten().or(menu.owner_id.clone());
            sqlx::query(
                "INSERT INTO forge_menus
                    (id, parent_id, title, title_i18n, menu_type, path, component_key, permission,
                     icon, redirect, active_path, link_url, iframe, enabled, visible, keep_alive,
                     fixed_tab, hide_tab, always_show, badge_dot, badge_text, query_params,
                     description, sort, owner_id, admin_edited)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                         $20,$21,$22,$23,$24,$25,TRUE)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                    component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                    link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                    fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                    badge_text=$21, query_params=$22, description=$23, sort=$24,
                    admin_edited=TRUE",
            )
            .bind(&menu.id)
            .bind(&menu.parent_id)
            .bind(&menu.title)
            .bind(json!(menu.title_i18n))
            .bind(&menu.menu_type)
            .bind(&menu.path)
            .bind(&menu.component_key)
            .bind(&menu.permission)
            .bind(&menu.icon)
            .bind(&menu.redirect)
            .bind(&menu.active_path)
            .bind(&menu.link_url)
            .bind(menu.iframe)
            .bind(menu.enabled)
            .bind(menu.visible)
            .bind(menu.keep_alive)
            .bind(menu.fixed_tab)
            .bind(menu.hide_tab)
            .bind(menu.always_show)
            .bind(menu.badge_dot)
            .bind(&menu.badge_text)
            .bind(json!(menu.query_params))
            .bind(&menu.description)
            .bind(menu.sort)
            .bind(&owner_id)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn delete_menu(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            sqlx::query("DELETE FROM forge_menus WHERE id = $1")
                .bind(&id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
            sqlx::query(
                "UPDATE forge_roles
                 SET menu_ids = COALESCE((
                     SELECT jsonb_agg(to_jsonb(elem))
                     FROM jsonb_array_elements_text(menu_ids) AS elem
                     WHERE elem <> $1
                 ), '[]'::jsonb)",
            )
            .bind(&id)
            .execute(&mut *tx)
            .await
            .map_err(map)?;
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn upsert_menu_seed(&self, menu: MenuRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_menus
                    (id, parent_id, title, title_i18n, menu_type, path, component_key, permission,
                     icon, redirect, active_path, link_url, iframe, enabled, visible, keep_alive,
                     fixed_tab, hide_tab, always_show, badge_dot, badge_text, query_params,
                     description, sort, owner_id, admin_edited)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                         $20,$21,$22,$23,$24,$25,FALSE)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                    component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                    link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                    fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                    badge_text=$21, query_params=$22, description=$23, sort=$24,
                    owner_id=$25, admin_edited=FALSE
                 WHERE forge_menus.owner_id = EXCLUDED.owner_id
                   AND forge_menus.admin_edited = FALSE",
            )
            .bind(&menu.id)
            .bind(&menu.parent_id)
            .bind(&menu.title)
            .bind(json!(menu.title_i18n))
            .bind(&menu.menu_type)
            .bind(&menu.path)
            .bind(&menu.component_key)
            .bind(&menu.permission)
            .bind(&menu.icon)
            .bind(&menu.redirect)
            .bind(&menu.active_path)
            .bind(&menu.link_url)
            .bind(menu.iframe)
            .bind(menu.enabled)
            .bind(menu.visible)
            .bind(menu.keep_alive)
            .bind(menu.fixed_tab)
            .bind(menu.hide_tab)
            .bind(menu.always_show)
            .bind(menu.badge_dot)
            .bind(&menu.badge_text)
            .bind(json!(menu.query_params))
            .bind(&menu.description)
            .bind(menu.sort)
            .bind(&menu.owner_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn reorder_menus(
        &self,
        parent_id: Option<String>,
        ordered_ids: Vec<String>,
    ) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            let siblings: Vec<String> = sqlx::query_scalar(
                "SELECT id FROM forge_menus WHERE parent_id IS NOT DISTINCT FROM $1 ORDER BY sort, id",
            )
            .bind(&parent_id)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;
            if siblings.len() != ordered_ids.len()
                || siblings.iter().collect::<HashSet<_>>()
                    != ordered_ids.iter().collect::<HashSet<_>>()
            {
                return Err("ordered_ids must contain every sibling exactly once".into());
            }
            for (index, id) in ordered_ids.iter().enumerate() {
                let result = sqlx::query(
                    "UPDATE forge_menus SET sort = $1
                     WHERE id = $2 AND parent_id IS NOT DISTINCT FROM $3",
                )
                .bind(index as i32)
                .bind(id)
                .bind(&parent_id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                if result.rows_affected() != 1 {
                    return Err("menu parent mismatch".into());
                }
            }
            tx.commit().await.map_err(map)?;
            Ok(())
        })
    }

    fn grant_all_enabled_menus_to_empty_non_wildcard_roles(&self) -> CatalogFuture<'_, u64> {
        Box::pin(async move {
            // Maintenance write: grants only, not an operator edit, so timestamps`r`n            // stay untouched.
            let result = sqlx::query(
                r#"
                WITH enabled AS (
                  SELECT COALESCE(jsonb_agg(id ORDER BY sort, id), '[]'::jsonb) AS ids
                  FROM forge_menus WHERE enabled = TRUE AND menu_type <> 'button'
                )
                UPDATE forge_roles r
                SET menu_ids = enabled.ids
                FROM enabled
                WHERE jsonb_array_length(r.menu_ids) = 0
                  AND r.builtin = FALSE
                "#,
            )
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(result.rows_affected())
        })
    }

    fn sync_menu_seeds(
        &self,
        active_owner_ids: &[String],
        seeds: Vec<MenuRecord>,
    ) -> CatalogFuture<'_, MenuSeedSyncReport> {
        let active_owner_ids = active_owner_ids.to_vec();
        Box::pin(async move {
            let mut tx = self.db.pool().begin().await.map_err(map)?;
            let mut report = MenuSeedSyncReport::default();
            let seed_ids: Vec<String> = seeds.iter().map(|s| s.id.clone()).collect();

            for menu in &seeds {
                let result = sqlx::query(
                    "INSERT INTO forge_menus
                        (id, parent_id, title, title_i18n, menu_type, path, component_key, permission,
                         icon, redirect, active_path, link_url, iframe, enabled, visible, keep_alive,
                         fixed_tab, hide_tab, always_show, badge_dot, badge_text, query_params,
                         description, sort, owner_id, admin_edited)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                             $20,$21,$22,$23,$24,$25,FALSE)
                     ON CONFLICT (id) DO UPDATE SET
                        parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                        component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                        link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                        fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                        badge_text=$21, query_params=$22, description=$23, sort=$24,
                        owner_id=$25, admin_edited=FALSE
                     WHERE forge_menus.owner_id = EXCLUDED.owner_id
                       AND forge_menus.admin_edited = FALSE",
                )
                .bind(&menu.id)
                .bind(&menu.parent_id)
                .bind(&menu.title)
                .bind(json!(menu.title_i18n))
                .bind(&menu.menu_type)
                .bind(&menu.path)
                .bind(&menu.component_key)
                .bind(&menu.permission)
                .bind(&menu.icon)
                .bind(&menu.redirect)
                .bind(&menu.active_path)
                .bind(&menu.link_url)
                .bind(menu.iframe)
                .bind(menu.enabled)
                .bind(menu.visible)
                .bind(menu.keep_alive)
                .bind(menu.fixed_tab)
                .bind(menu.hide_tab)
                .bind(menu.always_show)
                .bind(menu.badge_dot)
                .bind(&menu.badge_text)
                .bind(json!(menu.query_params))
                .bind(&menu.description)
                .bind(menu.sort)
                .bind(&menu.owner_id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                if result.rows_affected() > 0 {
                    report.upserted += 1;
                }
            }

            let stale: Vec<String> = sqlx::query_scalar(
                "SELECT id FROM forge_menus
                 WHERE owner_id IS NOT NULL
                   AND (
                     owner_id <> ALL($1)
                     OR NOT (id = ANY($2))
                   )",
            )
            .bind(&active_owner_ids)
            .bind(&seed_ids)
            .fetch_all(&mut *tx)
            .await
            .map_err(map)?;

            for id in &stale {
                sqlx::query("DELETE FROM forge_menus WHERE id = $1")
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(map)?;
                report.deleted += 1;
                let cleaned = sqlx::query(
                    "UPDATE forge_roles
                     SET menu_ids = COALESCE((
                         SELECT jsonb_agg(to_jsonb(elem))
                         FROM jsonb_array_elements_text(menu_ids) AS elem
                         WHERE elem <> $1
                     ), '[]'::jsonb)
                     WHERE menu_ids @> to_jsonb($1::text)",
                )
                .bind(id)
                .execute(&mut *tx)
                .await
                .map_err(map)?;
                report.role_links_removed += cleaned.rows_affected();
            }

            tx.commit().await.map_err(map)?;
            Ok(report)
        })
    }

    fn list_depts(&self) -> CatalogFuture<'_, Vec<DeptRecord>> {
        Box::pin(async move {
            let rows =
                sqlx::query_as::<_, (String, Option<String>, String, i32, String, Option<String>)>(
                    "SELECT id, parent_id, name, sort, status, tenant_id
                 FROM forge_depts ORDER BY sort, name",
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(
                    |(id, parent_id, name, sort, status, tenant_id)| DeptRecord {
                        id,
                        parent_id,
                        name,
                        sort,
                        status,
                        tenant_id,
                    },
                )
                .collect())
        })
    }

    fn get_dept(&self, id: String) -> CatalogFuture<'_, Option<DeptRecord>> {
        Box::pin(async move {
            let row =
                sqlx::query_as::<_, (String, Option<String>, String, i32, String, Option<String>)>(
                    "SELECT id, parent_id, name, sort, status, tenant_id
                 FROM forge_depts WHERE id = $1",
                )
                .bind(&id)
                .fetch_optional(self.db.pool())
                .await
                .map_err(map)?;
            Ok(row.map(
                |(id, parent_id, name, sort, status, tenant_id)| DeptRecord {
                    id,
                    parent_id,
                    name,
                    sort,
                    status,
                    tenant_id,
                },
            ))
        })
    }

    fn save_dept(&self, dept: DeptRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_depts (id, parent_id, name, sort, status, tenant_id)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id = EXCLUDED.parent_id,
                    name = EXCLUDED.name,
                    sort = EXCLUDED.sort,
                    status = EXCLUDED.status,
                    tenant_id = EXCLUDED.tenant_id",
            )
            .bind(&dept.id)
            .bind(&dept.parent_id)
            .bind(&dept.name)
            .bind(dept.sort)
            .bind(&dept.status)
            .bind(&dept.tenant_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn delete_dept(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_depts WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            Ok(())
        })
    }

    fn list_tenants(&self) -> CatalogFuture<'_, Vec<TenantRecord>> {
        Box::pin(async move {
            let rows = sqlx::query(
                "SELECT id, name, status, description, created_at, updated_at
                 FROM forge_tenants ORDER BY name ASC, id ASC",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(rows
                .into_iter()
                .map(|row| TenantRecord {
                    id: row.get("id"),
                    name: row.get("name"),
                    status: TenantStatus::parse(row.get::<String, _>("status").as_str())
                        .unwrap_or_default(),
                    description: row.get("description"),
                    created_at: row.get::<i64, _>("created_at") as u64,
                    updated_at: row.get::<i64, _>("updated_at") as u64,
                })
                .collect())
        })
    }

    fn get_tenant(&self, id: String) -> CatalogFuture<'_, Option<TenantRecord>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, name, status, description, created_at, updated_at
                 FROM forge_tenants WHERE id=$1",
            )
            .bind(&id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(row.map(|row| TenantRecord {
                id: row.get("id"),
                name: row.get("name"),
                status: TenantStatus::parse(row.get::<String, _>("status").as_str())
                    .unwrap_or_default(),
                description: row.get("description"),
                created_at: row.get::<i64, _>("created_at") as u64,
                updated_at: row.get::<i64, _>("updated_at") as u64,
            }))
        })
    }

    fn save_tenant(&self, tenant: TenantRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_tenants
                    (id, name, status, description, created_at, updated_at)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    name=EXCLUDED.name,
                    status=EXCLUDED.status,
                    description=EXCLUDED.description,
                    updated_at=EXCLUDED.updated_at",
            )
            .bind(&tenant.id)
            .bind(&tenant.name)
            .bind(tenant.status.as_str())
            .bind(&tenant.description)
            .bind(tenant.created_at as i64)
            .bind(tenant.updated_at as i64)
            .execute(self.db.pool())
            .await
            .map_err(catalog_db)?;
            Ok(())
        })
    }

    fn delete_tenant(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_tenants WHERE id=$1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(catalog_db)?;
            Ok(())
        })
    }

    fn list_dict_types(&self) -> CatalogFuture<'_, Vec<DictTypeRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, String, String)>(
                "SELECT id, code, name FROM forge_dict_types ORDER BY code",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(|(id, code, name)| DictTypeRecord { id, code, name })
                .collect())
        })
    }

    fn save_dict_type(&self, row: DictTypeRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_dict_types (id, code, name) VALUES ($1,$2,$3)
                 ON CONFLICT (id) DO UPDATE SET code = EXCLUDED.code, name = EXCLUDED.name",
            )
            .bind(&row.id)
            .bind(&row.code)
            .bind(&row.name)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }

    fn delete_dict_type(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_dict_types WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }

    fn list_dict_items(&self, type_code: Option<String>) -> CatalogFuture<'_, Vec<DictItemRecord>> {
        Box::pin(async move {
            let rows = if let Some(code) = type_code {
                sqlx::query_as::<_, (String, String, String, JsonValue, String, i32)>(
                    "SELECT id, type_code, label, label_i18n, value, sort FROM forge_dict_items
                     WHERE type_code = $1 ORDER BY sort, label",
                )
                .bind(code)
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            } else {
                sqlx::query_as::<_, (String, String, String, JsonValue, String, i32)>(
                    "SELECT id, type_code, label, label_i18n, value, sort FROM forge_dict_items
                     ORDER BY sort, label",
                )
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?
            };
            Ok(rows
                .into_iter()
                .map(
                    |(id, type_code, label, label_i18n, value, sort)| DictItemRecord {
                        id,
                        type_code,
                        label,
                        label_i18n: serde_json::from_value(label_i18n).unwrap_or_default(),
                        value,
                        sort,
                    },
                )
                .collect())
        })
    }

    fn save_dict_item(&self, row: DictItemRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_dict_items (id, type_code, label, label_i18n, value, sort)
                 VALUES ($1,$2,$3,$4,$5,$6)
                 ON CONFLICT (id) DO UPDATE SET
                    type_code = EXCLUDED.type_code,
                    label = EXCLUDED.label,
                    label_i18n = EXCLUDED.label_i18n,
                    value = EXCLUDED.value,
                    sort = EXCLUDED.sort",
            )
            .bind(&row.id)
            .bind(&row.type_code)
            .bind(&row.label)
            .bind(json!(row.label_i18n))
            .bind(&row.value)
            .bind(row.sort)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }

    fn delete_dict_item(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_dict_items WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }

    fn list_params(&self) -> CatalogFuture<'_, Vec<ParamRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, String, String, Option<String>)>(
                "SELECT id, param_key, param_value, remark FROM forge_params ORDER BY param_key",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(|(id, key, value, remark)| ParamRecord {
                    id,
                    key,
                    value,
                    remark,
                })
                .collect())
        })
    }

    fn save_param(&self, row: ParamRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_params (id, param_key, param_value, remark)
                 VALUES ($1,$2,$3,$4)
                 ON CONFLICT (id) DO UPDATE SET
                    param_key = EXCLUDED.param_key,
                    param_value = EXCLUDED.param_value,
                    remark = EXCLUDED.remark",
            )
            .bind(&row.id)
            .bind(&row.key)
            .bind(&row.value)
            .bind(&row.remark)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            self.invalidate_config_cache();
            Ok(())
        })
    }

    fn delete_param(&self, id: String) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query("DELETE FROM forge_params WHERE id = $1")
                .bind(&id)
                .execute(self.db.pool())
                .await
                .map_err(map)?;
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
            sqlx::query(
                "INSERT INTO forge_login_logs
                    (id, username, user_id, success, message, at_unix, entry)
                 VALUES ($1,$2,$3,$4,$5,$6,$7)",
            )
            .bind(&log.id)
            .bind(&log.username)
            .bind(&log.user_id)
            .bind(log.success)
            .bind(&log.message)
            .bind(log.at_unix as i64)
            .bind(&log.entry)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn list_login_logs(&self) -> CatalogFuture<'_, Vec<LoginLogRecord>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    Option<String>,
                    bool,
                    String,
                    i64,
                    Option<String>,
                ),
            >(
                "SELECT id, username, user_id, success, message, at_unix, entry
                 FROM forge_login_logs ORDER BY created_at DESC LIMIT 2000",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(
                    |(id, username, user_id, success, message, at_unix, entry)| LoginLogRecord {
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix: at_unix as u64,
                        entry,
                    },
                )
                .collect())
        })
    }

    fn login_logs_page(
        &self,
        query: Option<String>,
        offset: u64,
        limit: u64,
        tenant_user_ids: Option<Vec<String>>,
    ) -> CatalogFuture<'_, (Vec<LoginLogRecord>, u64)> {
        Box::pin(async move {
            let needle = query.unwrap_or_default().trim().to_string();
            let scoped = tenant_user_ids.is_some();
            let ids = tenant_user_ids.unwrap_or_default();
            let (count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_login_logs
                 WHERE (NOT $2 OR user_id = ANY($3))
                   AND (
                        $1 = ''
                        OR strpos(lower(username), lower($1)) > 0
                        OR strpos(lower(message), lower($1)) > 0
                        OR (entry IS NOT NULL AND strpos(lower(entry), lower($1)) > 0)
                   )",
            )
            .bind(&needle)
            .bind(scoped)
            .bind(&ids)
            .fetch_one(self.db.pool())
            .await
            .map_err(map)?;
            let rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    Option<String>,
                    bool,
                    String,
                    i64,
                    Option<String>,
                ),
            >(
                "SELECT id, username, user_id, success, message, at_unix, entry
                 FROM forge_login_logs
                 WHERE (NOT $4 OR user_id = ANY($5))
                   AND (
                        $3 = ''
                        OR strpos(lower(username), lower($3)) > 0
                        OR strpos(lower(message), lower($3)) > 0
                        OR (entry IS NOT NULL AND strpos(lower(entry), lower($3)) > 0)
                   )
                 ORDER BY created_at DESC LIMIT $1 OFFSET $2",
            )
            .bind(limit as i64)
            .bind(offset as i64)
            .bind(&needle)
            .bind(scoped)
            .bind(&ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let items = rows
                .into_iter()
                .map(
                    |(id, username, user_id, success, message, at_unix, entry)| LoginLogRecord {
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix: at_unix as u64,
                        entry,
                    },
                )
                .collect();
            Ok((items, count as u64))
        })
    }

    fn get_user_extra(&self, user_id: String) -> CatalogFuture<'_, UserProfileExtra> {
        Box::pin(async move {
            let row = sqlx::query_as::<_, (JsonValue, Option<String>)>(
                "SELECT role_ids, dept_id FROM forge_user_extras WHERE user_id = $1",
            )
            .bind(&user_id)
            .fetch_optional(self.db.pool())
            .await
            .map_err(map)?;
            match row {
                Some((role_ids, dept_id)) => Ok(UserProfileExtra {
                    role_ids: serde_json::from_value(role_ids).map_err(|e| e.to_string())?,
                    dept_id,
                }),
                None => Ok(UserProfileExtra {
                    role_ids: Vec::new(),
                    dept_id: None,
                }),
            }
        })
    }

    fn set_user_extra(&self, user_id: String, extra: UserProfileExtra) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_user_extras (user_id, role_ids, dept_id)
                 VALUES ($1,$2,$3)
                 ON CONFLICT (user_id) DO UPDATE SET
                    role_ids = EXCLUDED.role_ids,
                    dept_id = EXCLUDED.dept_id",
            )
            .bind(&user_id)
            .bind(json!(extra.role_ids))
            .bind(&extra.dept_id)
            .execute(self.db.pool())
            .await
            .map_err(map)?;
            Ok(())
        })
    }

    fn list_user_extras(&self) -> CatalogFuture<'_, Vec<(String, UserProfileExtra)>> {
        Box::pin(async move {
            let rows = sqlx::query_as::<_, (String, JsonValue, Option<String>)>(
                "SELECT user_id, role_ids, dept_id FROM forge_user_extras ORDER BY user_id",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let mut out = Vec::with_capacity(rows.len());
            for (user_id, role_ids, dept_id) in rows {
                out.push((
                    user_id,
                    UserProfileExtra {
                        role_ids: serde_json::from_value(role_ids).map_err(|e| e.to_string())?,
                        dept_id,
                    },
                ));
            }
            Ok(out)
        })
    }

    fn permissions_for_roles(&self, role_ids: Vec<String>) -> CatalogFuture<'_, Vec<String>> {
        Box::pin(async move {
            if role_ids.is_empty() {
                return Ok(Vec::new());
            }
            let rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                "SELECT {ROLE_COLUMNS} FROM forge_roles WHERE id = ANY($1)"
            )))
            .bind(&role_ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let roles: Vec<RoleRecord> = rows
                .iter()
                .map(role_from_row)
                .collect::<CatalogResult<Vec<_>>>()?;
            let mut node_ids: Vec<String> = roles
                .iter()
                .flat_map(|r| r.menu_ids.iter().cloned())
                .collect();
            node_ids.sort();
            node_ids.dedup();
            let menus: Vec<MenuRecord> = if node_ids.is_empty() {
                Vec::new()
            } else {
                let menu_rows = sqlx::query(sqlx::AssertSqlSafe(format!(
                    "SELECT {MENU_COLUMNS} FROM forge_menus WHERE id = ANY($1)"
                )))
                .bind(&node_ids)
                .fetch_all(self.db.pool())
                .await
                .map_err(map)?;
                menu_rows
                    .iter()
                    .map(menu_from_row)
                    .collect::<CatalogResult<Vec<_>>>()?
            };
            Ok(permissions_from_roles(&roles, &menus))
        })
    }

    fn dashboard_stats(
        &self,
        user_count: usize,
        session_count: usize,
        tenant_user_ids: Option<Vec<String>>,
    ) -> CatalogFuture<'_, JsonValue> {
        Box::pin(async move {
            let today = (forge_auth::unix_now() / 86_400) as i64;
            let scoped = tenant_user_ids.is_some();
            let ids = tenant_user_ids.unwrap_or_default();
            let (roles, menus, login_logs, login_today) =
                sqlx::query_as::<_, (i64, i64, i64, i64)>(
                    "SELECT
                    (SELECT COUNT(*) FROM forge_roles) AS roles,
                    (SELECT COUNT(*) FROM forge_menus) AS menus,
                    (SELECT COUNT(*) FROM forge_login_logs
                        WHERE NOT $2 OR user_id = ANY($3)) AS login_logs,
                    (SELECT COUNT(*) FROM forge_login_logs
                       WHERE success AND at_unix / 86400 = $1
                         AND (NOT $2 OR user_id = ANY($3))) AS login_today",
                )
                .bind(today)
                .bind(scoped)
                .bind(&ids)
                .fetch_one(self.db.pool())
                .await
                .map_err(map)?;
            let role_rows = sqlx::query_as::<_, (String, String, i64)>(
                "SELECT r.id, r.name, COUNT(ue.user_id)::BIGINT AS value
                 FROM forge_roles r
                 JOIN forge_user_extras ue ON ue.role_ids ? r.id
                 WHERE NOT $1 OR ue.user_id = ANY($2)
                 GROUP BY r.id, r.name
                 ORDER BY value DESC, r.name ASC",
            )
            .bind(scoped)
            .bind(&ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let role_distribution: Vec<JsonValue> = role_rows
                .into_iter()
                .map(|(id, name, value)| json!({ "id": id, "name": name, "value": value }))
                .collect();

            let first_day = today.saturating_sub(6);
            let trend_rows = sqlx::query_as::<_, (i64, i64, i64)>(
                "SELECT at_unix / 86400 AS day_unix,
                        COUNT(*) FILTER (WHERE success)::BIGINT AS success,
                        COUNT(*) FILTER (WHERE NOT success)::BIGINT AS failed
                 FROM forge_login_logs
                 WHERE at_unix >= $1
                   AND (NOT $2 OR user_id = ANY($3))
                 GROUP BY day_unix",
            )
            .bind(first_day.saturating_mul(86_400))
            .bind(scoped)
            .bind(&ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let by_day: HashMap<i64, (i64, i64)> = trend_rows
                .into_iter()
                .map(|(day, success, failed)| (day, (success, failed)))
                .collect();
            let login_trend: Vec<JsonValue> = (0..7)
                .map(|offset| {
                    let day_unix = first_day + offset;
                    let (success, failed) = by_day.get(&day_unix).copied().unwrap_or_default();
                    json!({
                        "day_unix": day_unix,
                        "success": success,
                        "failed": failed,
                    })
                })
                .collect();

            let recent_rows = sqlx::query_as::<
                _,
                (
                    String,
                    String,
                    Option<String>,
                    bool,
                    String,
                    i64,
                    Option<String>,
                ),
            >(
                "SELECT id, username, user_id, success, message, at_unix, entry
                 FROM forge_login_logs
                 WHERE NOT $1 OR user_id = ANY($2)
                 ORDER BY at_unix DESC LIMIT 8",
            )
            .bind(scoped)
            .bind(&ids)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let recent_logins: Vec<JsonValue> = recent_rows
                .into_iter()
                .map(
                    |(id, username, user_id, success, message, at_unix, entry)| {
                        json!({
                            "id": id,
                            "username": username,
                            "user_id": user_id,
                            "success": success,
                            "message": message,
                            "at_unix": at_unix,
                            "entry": entry,
                        })
                    },
                )
                .collect();
            Ok(json!({
                "users": user_count,
                "roles": roles,
                "menus": menus,
                "sessions": session_count,
                "login_today": login_today,
                "login_logs": login_logs,
                "login_trend": login_trend,
                "role_distribution": role_distribution,
                "recent_logins": recent_logins,
            }))
        })
    }
}
