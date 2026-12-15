use crate::catalog::*;
use super::*;

impl DashboardStore for PgCatalog {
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
                "SELECT r.id, r.name, COUNT(m.user_id)::BIGINT AS value
                 FROM forge_roles r
                 JOIN forge_user_tenants m
                   ON m.tenant_id = r.tenant_id AND m.role_ids ? r.id
                 WHERE NOT $1 OR m.user_id = ANY($2)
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
