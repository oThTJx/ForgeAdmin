//! Fixture: every `FROM|JOIN|INSERT INTO|UPDATE|DELETE FROM|ALTER TABLE`
//! shape the gate accepts, plus the near-misses it must not read as tables:
//! prose, `EXTRACT(... FROM ...)`, `FOR UPDATE SKIP LOCKED`, CTE names, system
//! catalogs and interpolated identifiers.

pub fn startup_banner(addr: &str) -> String {
    // Prose: `from FORGE_ADMIN_PASSWORD` is not a table.
    format!("login: POST /auth/login (username=admin; password from FORGE_ADMIN_PASSWORD) at {addr}")
}

pub async fn claim(pool: &sqlx::PgPool) -> Result<String, sqlx::Error> {
    sqlx::query_scalar::<_, String>(
        "SELECT id FROM forge_orders WHERE tenant_id = $1 FOR UPDATE SKIP LOCKED LIMIT 1",
    )
    .bind("t1")
    .fetch_one(pool)
    .await
}

pub async fn archive(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    // CTE: `moved` is an alias, not a table; only `forge_orders` counts.
    sqlx::query(
        "WITH moved AS (
             DELETE FROM forge_orders WHERE tenant_id = $1 RETURNING id
         )
         INSERT INTO forge_demo_audit (id, tenant_id)
         SELECT id, $1 FROM moved",
    )
    .bind("t1")
    .execute(pool)
    .await
    .map(|_| ())
}

pub async fn refresh(pool: &sqlx::PgPool) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE forge_orders SET tenant_id = $2 WHERE id = $1")
        .bind("o1")
        .bind("t2")
        .execute(pool)
        .await
        .map(|_| ())
}

pub async fn day_of(pool: &sqlx::PgPool) -> Result<i32, sqlx::Error> {
    // `EXTRACT(DAY FROM ...)` is not a `FROM` target.
    sqlx::query_scalar::<_, i32>(
        "SELECT EXTRACT(DAY FROM now())::int FROM forge_orders ORDER BY id LIMIT 1",
    )
    .fetch_one(pool)
    .await
}

pub async fn columns(pool: &sqlx::PgPool) -> Result<Vec<String>, sqlx::Error> {
    // System catalogs are not shipped schema.
    sqlx::query_scalar::<_, String>(
        "SELECT table_name::text FROM information_schema.columns
          WHERE table_schema = 'public' ORDER BY table_name",
    )
    .fetch_all(pool)
    .await
}

pub async fn delete(pool: &sqlx::PgPool, table: &str) -> Result<(), sqlx::Error> {
    // Interpolated identifiers cannot be resolved statically and are ignored.
    sqlx::query(sqlx::AssertSqlSafe(format!("DELETE FROM {table} WHERE id = $1")))
        .bind("o1")
        .execute(pool)
        .await
        .map(|_| ())
}