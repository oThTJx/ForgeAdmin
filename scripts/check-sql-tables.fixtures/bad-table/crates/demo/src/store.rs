//! Fixture: `forge_usage_daily` has no migration, so the gate must fail.

pub async fn count(pool: &sqlx::PgPool) -> Result<i64, sqlx::Error> {
    sqlx::query_scalar::<_, i64>(
        "SELECT COALESCE(SUM(total), 0)::bigint FROM forge_usage_daily
          WHERE tenant_product_id = $1",
    )
    .bind("t1:p1")
    .fetch_one(pool)
    .await
}

pub async fn insert(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("INSERT INTO forge_orders (id, tenant_id) VALUES ($1, $2)")
        .bind("o1")
        .bind("t1")
        .execute(pool)
        .await
        .map(|_| ())
}