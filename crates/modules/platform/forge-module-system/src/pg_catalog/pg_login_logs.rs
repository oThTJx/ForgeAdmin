use super::*;
use crate::catalog::*;

impl LoginLogStore for PgCatalog {
    fn append_login_log(&self, log: LoginLogRecord) -> CatalogFuture<'_, ()> {
        Box::pin(async move {
            sqlx::query(
                "INSERT INTO forge_login_logs
                    (id, username, user_id, success, message, at_unix, entry, data_scope, tenant_id)
                 VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)",
            )
            .bind(&log.id)
            .bind(&log.username)
            .bind(&log.user_id)
            .bind(log.success)
            .bind(&log.message)
            .bind(log.at_unix as i64)
            .bind(&log.entry)
            .bind(log.data_scope.as_str())
            .bind(&log.tenant_id)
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
                    String,
                    Option<String>,
                ),
            >(
                "SELECT id, username, user_id, success, message, at_unix, entry, data_scope, tenant_id
                 FROM forge_login_logs ORDER BY created_at DESC LIMIT 2000",
            )
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            Ok(rows
                .into_iter()
                .map(
                    |(
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix,
                        entry,
                        data_scope,
                        tenant_id,
                    )| LoginLogRecord {
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix: at_unix as u64,
                        entry,
                        data_scope: RoleScope::parse_or_tenant(&data_scope),
                        tenant_id,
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
        scope: Option<(RoleScope, Option<String>)>,
    ) -> CatalogFuture<'_, (Vec<LoginLogRecord>, u64)> {
        Box::pin(async move {
            let needle = query.unwrap_or_default().trim().to_string();
            let (scope_data, scope_tenant) = match &scope {
                Some((data_scope, tenant_id)) => (Some(data_scope.as_str()), tenant_id.clone()),
                None => (None, None),
            };
            let (count,): (i64,) = sqlx::query_as(
                "SELECT COUNT(*) FROM forge_login_logs
                 WHERE ($2::text IS NULL OR data_scope = $2)
                   AND (
                        $2 IS NULL
                        OR ($2 = 'deployment' AND tenant_id IS NULL)
                        OR ($2 = 'tenant' AND tenant_id IS NOT DISTINCT FROM $3)
                   )
                   AND (
                        $1 = ''
                        OR strpos(lower(username), lower($1)) > 0
                        OR strpos(lower(message), lower($1)) > 0
                        OR (entry IS NOT NULL AND strpos(lower(entry), lower($1)) > 0)
                   )",
            )
            .bind(&needle)
            .bind(scope_data)
            .bind(&scope_tenant)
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
                    String,
                    Option<String>,
                ),
            >(
                "SELECT id, username, user_id, success, message, at_unix, entry, data_scope, tenant_id
                 FROM forge_login_logs
                 WHERE ($4::text IS NULL OR data_scope = $4)
                   AND (
                        $4 IS NULL
                        OR ($4 = 'deployment' AND tenant_id IS NULL)
                        OR ($4 = 'tenant' AND tenant_id IS NOT DISTINCT FROM $5)
                   )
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
            .bind(scope_data)
            .bind(&scope_tenant)
            .fetch_all(self.db.pool())
            .await
            .map_err(map)?;
            let items = rows
                .into_iter()
                .map(
                    |(
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix,
                        entry,
                        data_scope,
                        tenant_id,
                    )| LoginLogRecord {
                        id,
                        username,
                        user_id,
                        success,
                        message,
                        at_unix: at_unix as u64,
                        entry,
                        data_scope: RoleScope::parse_or_tenant(&data_scope),
                        tenant_id,
                    },
                )
                .collect();
            Ok((items, count as u64))
        })
    }
}
