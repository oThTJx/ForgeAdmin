use super::*;

impl ControlPlaneStore {
    pub fn new(db: PgDatabase) -> Self {
        Self { db }
    }

    pub async fn ensure_schema(&self) -> StoreResult<()> {
        // One owner, one baseline. Skip DDL when the host migration already
        // applied it; test/tooling databases create the same baseline here.
        let baseline_present: (bool,) = sqlx::query_as(
            "SELECT EXISTS (
                SELECT 1 FROM information_schema.tables
                WHERE table_schema = 'public' AND table_name = 'forge_ai_invocation'
             )",
        )
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        if !baseline_present.0 {
            sqlx::raw_sql(sqlx::AssertSqlSafe(SCHEMA_SQL))
                .execute(self.db.pool())
                .await
                .map_err(map_db)?;
        }
        Ok(())
    }

    pub async fn is_control_plane_empty(&self) -> StoreResult<bool> {
        let (count,): (i64,) = sqlx::query_as(
            "SELECT (
                (SELECT COUNT(*) FROM forge_ai_provider_connection) +
                (SELECT COUNT(*) FROM forge_ai_model_deployment) +
                (SELECT COUNT(*) FROM forge_ai_route)
             )",
        )
        .fetch_one(self.db.pool())
        .await
        .map_err(map_db)?;
        Ok(count == 0)
    }
}
