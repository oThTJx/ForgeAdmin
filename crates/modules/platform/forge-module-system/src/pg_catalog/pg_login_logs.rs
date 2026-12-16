use super::*;
use crate::catalog::*;

impl LoginLogStore for PgCatalog {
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
}
