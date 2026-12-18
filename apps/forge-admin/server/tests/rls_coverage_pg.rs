//! RLS coverage gate: every tenant-owned `public` table in the *shipped*
//! migration chain must be enforced, or explicitly exempted (ADR-031 §9).
//!
//! `database::rls::verify` runs at boot against whatever the database already
//! has; this test applies the whole chain to an empty database first, so a
//! tenant table that ships without policies fails CI instead of the next boot,
//! and it fails for the shape that breaks the product branch
//! (`tenant_product_id` without `tenant_id`), which no policy can express.
//!
//! Runs when `FORGE_TEST_DATABASE_URL` (or `FORGE_DATABASE_URL`) points at a
//! role allowed to `CREATE DATABASE`; soft-skips otherwise. Set
//! `FORGE_REQUIRE_PG_TESTS=1` to make a missing URL a failure (CI).
//! `FORGE_RLS_SELFTEST=uncovered` is the negative control CI runs: it injects
//! an unclassified tenant table, and the gate must fail.

use std::collections::{BTreeMap, BTreeSet};

use forge_admin_server::database;
use forge_data_postgres::PgDatabase;
use sqlx::{PgPool, Row};

/// The four policies the RLS owner installs on every enforced table.
const REQUIRED_POLICIES: [&str; 4] = [
    "forge_tenant_select",
    "forge_tenant_insert",
    "forge_tenant_update",
    "forge_tenant_delete",
];

fn base_url() -> Option<String> {
    for key in ["FORGE_TEST_DATABASE_URL", "FORGE_DATABASE_URL"] {
        if let Ok(url) = std::env::var(key) {
            if !url.trim().is_empty() {
                return Some(url);
            }
        }
    }
    assert!(
        std::env::var("FORGE_REQUIRE_PG_TESTS").is_err(),
        "FORGE_REQUIRE_PG_TESTS=1 but no FORGE_TEST_DATABASE_URL/FORGE_DATABASE_URL is set"
    );
    None
}

fn with_database(url: &str, database: &str) -> String {
    match url.rfind('/') {
        Some(index) => format!("{}/{}", &url[..index], database),
        None => url.to_string(),
    }
}

fn time_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}

/// The exemption array declared by the RLS migration itself: the SQL is the
/// authority, [`database::rls::TENANT_RLS_EXEMPT`] carries the reasons.
fn sql_exemptions() -> BTreeSet<String> {
    let sql = include_str!("../src/database/rls/migrations/0001_policies.sql");
    let start = sql
        .find("exempt text[] := ARRAY[")
        .expect("RLS migration must declare `exempt text[] := ARRAY[...]`");
    let tail = &sql[start..];
    let end = tail
        .find("]::text[]")
        .expect("RLS exemption array must close with `]::text[]`");
    let mut names = BTreeSet::new();
    let mut current = String::new();
    let mut inside = false;
    for character in tail[..end].chars() {
        match character {
            '\'' if inside => {
                names.insert(std::mem::take(&mut current));
                inside = false;
            }
            '\'' => inside = true,
            _ if inside => current.push(character),
            _ => {}
        }
    }
    assert!(
        !names.is_empty(),
        "RLS exemption array parsed empty; the SQL shape changed"
    );
    names
}

/// Tenant tables as the policy owner sees them: name, enforcement, policy names.
struct TenantTable {
    name: String,
    rls_enabled: bool,
    rls_forced: bool,
    has_tenant_product_id: bool,
    policies: Vec<String>,
}

async fn tenant_tables(db: &PgDatabase) -> Vec<TenantTable> {
    let rows = sqlx::query(
        r#"
        SELECT c.relname AS table_name,
               c.relrowsecurity AS rls_enabled,
               c.relforcerowsecurity AS rls_forced,
               EXISTS (
                   SELECT 1 FROM information_schema.columns d
                   WHERE d.table_schema = 'public' AND d.table_name = c.relname
                     AND d.column_name = 'tenant_product_id'
               ) AS has_tenant_product_id
          FROM pg_class c
          JOIN pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = 'public'
           AND c.relkind = 'r'
           AND EXISTS (
               SELECT 1 FROM information_schema.columns col
               WHERE col.table_schema = 'public' AND col.table_name = c.relname
                 AND col.column_name IN ('tenant_id', 'tenant_product_id')
           )
         ORDER BY c.relname
        "#,
    )
    .fetch_all(db.pool())
    .await
    .expect("tenant tables");

    let mut policies: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let policy_rows = sqlx::query(
        "SELECT tablename, policyname FROM pg_policies
          WHERE schemaname = 'public' AND policyname LIKE 'forge_tenant_%'
          ORDER BY tablename, policyname",
    )
    .fetch_all(db.pool())
    .await
    .expect("tenant policies");
    for row in policy_rows {
        policies
            .entry(row.get::<String, _>("tablename"))
            .or_default()
            .push(row.get::<String, _>("policyname"));
    }

    rows.into_iter()
        .map(|row| {
            let name: String = row.get("table_name");
            let installed = policies.get(&name).cloned().unwrap_or_default();
            TenantTable {
                rls_enabled: row.get("rls_enabled"),
                rls_forced: row.get("rls_forced"),
                has_tenant_product_id: row.get("has_tenant_product_id"),
                policies: installed,
                name,
            }
        })
        .collect()
}

/// `tenant_product_id` without `tenant_id` cannot express the product branch:
/// the tenant half of every policy compares `tenant_id`.
async fn product_tables_without_tenant(db: &PgDatabase) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT c.relname::text
           FROM pg_class c
           JOIN pg_namespace n ON n.oid = c.relnamespace
          WHERE n.nspname = 'public' AND c.relkind = 'r'
            AND EXISTS (SELECT 1 FROM information_schema.columns d
                         WHERE d.table_schema = 'public' AND d.table_name = c.relname
                           AND d.column_name = 'tenant_product_id')
            AND NOT EXISTS (SELECT 1 FROM information_schema.columns d
                             WHERE d.table_schema = 'public' AND d.table_name = c.relname
                               AND d.column_name = 'tenant_id')
          ORDER BY c.relname",
    )
    .fetch_all(db.pool())
    .await
    .expect("product tables without tenant_id")
}

/// Negative control: `FORGE_RLS_SELFTEST=uncovered` ships an unclassified
/// tenant table into the fresh database, so the gate must fail. CI runs it, so
/// a passing suite cannot silently stop covering anything.
async fn seed_selftest_gap(db: &PgDatabase) {
    if std::env::var("FORGE_RLS_SELFTEST").as_deref() != Ok("uncovered") {
        return;
    }
    sqlx::query(
        "CREATE TABLE public.forge_rls_selftest (id text PRIMARY KEY, tenant_id text NOT NULL)",
    )
    .execute(db.pool())
    .await
    .expect("create selftest table");
}

#[tokio::test]
async fn every_tenant_table_is_enforced_or_exempt() {
    let exemptions = sql_exemptions();
    let typed: BTreeSet<String> = database::rls::TENANT_RLS_EXEMPT
        .iter()
        .map(|(name, _)| (*name).to_string())
        .collect();
    assert_eq!(
        exemptions, typed,
        "RLS SQL exemptions and database::rls::TENANT_RLS_EXEMPT disagree"
    );

    let Some(url) = base_url() else {
        eprintln!("skipping: no test database url");
        return;
    };

    let admin = PgPool::connect(&with_database(&url, "postgres"))
        .await
        .expect("connect admin database");
    let suffix = format!("{}_{}", std::process::id(), time_nanos());
    let database_name = format!("forge_rls_coverage_{suffix}");

    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{database_name}\" WITH (FORCE)"
    )))
    .execute(&admin)
    .await;
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "CREATE DATABASE \"{database_name}\""
    )))
    .execute(&admin)
    .await
    .expect("create database");

    let db = PgDatabase::connect(&with_database(&url, &database_name))
        .await
        .expect("connect fresh database");
    // Same chain as `migrations_gate.rs`: host baseline, every Module fragment
    // and the post-schema RLS owner.
    database::apply(&db, database::all_module_fragments())
        .await
        .expect("migrations");
    database::rls::verify(&db).await.expect("boot RLS verify");

    seed_selftest_gap(&db).await;

    let tables = tenant_tables(&db).await;
    let product_without_tenant = product_tables_without_tenant(&db).await;

    let mut unenforced = Vec::new();
    let mut thin_policies = Vec::new();
    let mut stale_exemptions = Vec::new();
    let mut enforced = 0usize;
    let mut exempt = 0usize;

    for table in &tables {
        let is_exempt = exemptions.contains(&table.name);
        if is_exempt {
            exempt += 1;
            // Exemptions are the tenant-resolution boundary (login, member
            // token, API key, webhook binding), so some of them carry
            // `tenant_product_id` for cross-product resolution at auth time;
            // they are checked for shape below, not for enforcement.
            if table.rls_enabled {
                stale_exemptions.push(table.name.clone());
            }
            continue;
        }

        let missing: Vec<&str> = REQUIRED_POLICIES
            .iter()
            .copied()
            .filter(|policy| !table.policies.iter().any(|installed| installed == policy))
            .collect();
        if !table.rls_enabled || !table.rls_forced {
            unenforced.push(format!(
                "{} (enabled={}, forced={})",
                table.name, table.rls_enabled, table.rls_forced
            ));
        } else if !missing.is_empty() {
            thin_policies.push(format!("{} (missing {})", table.name, missing.join(", ")));
        } else {
            enforced += 1;
        }
    }

    let total = tables.len();
    let product_scoped = tables
        .iter()
        .filter(|table| table.has_tenant_product_id)
        .count();

    drop(db);
    let _ = sqlx::query(sqlx::AssertSqlSafe(format!(
        "DROP DATABASE IF EXISTS \"{database_name}\" WITH (FORCE)"
    )))
    .execute(&admin)
    .await;

    assert!(
        total > 0,
        "no tenant-owned table found; the migration chain did not apply"
    );
    assert!(
        unenforced.is_empty(),
        "tenant-owned tables without row-level security:\n  {}\n\
         add policies in `database/rls/migrations/` or an exemption with a reason",
        unenforced.join("\n  ")
    );
    assert!(
        thin_policies.is_empty(),
        "tenant-owned tables without the four forge_tenant_* policies:\n  {}",
        thin_policies.join("\n  ")
    );
    assert!(
        product_without_tenant.is_empty(),
        "tables carrying tenant_product_id but not tenant_id break the product RLS branch:\n  {}",
        product_without_tenant.join("\n  ")
    );
    assert!(
        stale_exemptions.is_empty(),
        "exemptions that no longer apply (RLS is now enabled):\n  {}\n\
         remove them from `database/rls/migrations/0001_policies.sql`",
        stale_exemptions.join("\n  ")
    );

    eprintln!(
        "note: {enforced} tenant table(s) enforced, {exempt} exempt, {product_scoped} product-scoped"
    );
}
