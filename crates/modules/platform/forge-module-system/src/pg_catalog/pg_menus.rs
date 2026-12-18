use super::*;
use crate::catalog::*;

impl MenuStore for PgCatalog {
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
                     description, sort, owner_id, surface, admin_edited)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                         $20,$21,$22,$23,$24,$25,$26,TRUE)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                    component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                    link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                    fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                    badge_text=$21, query_params=$22, description=$23, sort=$24,
                    surface=$26, admin_edited=TRUE",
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
            .bind(menu.surface.as_str())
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
                     description, sort, owner_id, surface, admin_edited)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                         $20,$21,$22,$23,$24,$25,$26,FALSE)
                 ON CONFLICT (id) DO UPDATE SET
                    parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                    component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                    link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                    fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                    badge_text=$21, query_params=$22, description=$23, sort=$24,
                    owner_id=$25, surface=$26, admin_edited=FALSE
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
            .bind(menu.surface.as_str())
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
                         description, sort, owner_id, surface, admin_edited)
                     VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,
                             $20,$21,$22,$23,$24,$25,$26,FALSE)
                     ON CONFLICT (id) DO UPDATE SET
                        parent_id=$2, title=$3, title_i18n=$4, menu_type=$5, path=$6,
                        component_key=$7, permission=$8, icon=$9, redirect=$10, active_path=$11,
                        link_url=$12, iframe=$13, enabled=$14, visible=$15, keep_alive=$16,
                        fixed_tab=$17, hide_tab=$18, always_show=$19, badge_dot=$20,
                        badge_text=$21, query_params=$22, description=$23, sort=$24,
                        owner_id=$25, surface=$26, admin_edited=FALSE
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
                .bind(menu.surface.as_str())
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
}
