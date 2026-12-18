//! Empty-database boot, baseline↔chain parity and N-1 upgrade gates (ADR-033).
//!
//! Runs when `FORGE_TEST_DATABASE_URL` (or `FORGE_DATABASE_URL`) points at a
//! Postgres role allowed to `CREATE DATABASE`. Set `FORGE_REQUIRE_PG_TESTS=1`
//! to make a missing URL a failure (CI).

use forge_admin_server::database;
use forge_data_postgres::PgDatabase;
use forge_module_system::PgCatalog;
use sqlx::{PgPool, Row};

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

async fn reset_database(admin: &PgPool, database: &str) {
    let drop = format!("DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)");
    let _ = sqlx::query(sqlx::AssertSqlSafe(drop)).execute(admin).await;
    let create = format!("CREATE DATABASE \"{database}\"");
    sqlx::query(sqlx::AssertSqlSafe(create))
        .execute(admin)
        .await
        .expect("create database");
}

async fn schema_facts(db: &PgDatabase) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT fact FROM (
            SELECT 'col:'||table_name||':'||ordinal_position::text||':'||column_name||':'||data_type
                   ||':'||is_nullable||':'||COALESCE(column_default,'') AS fact
              FROM information_schema.columns WHERE table_schema='public'
            UNION ALL
            SELECT 'con:'||c.conrelid::regclass::text||':'||c.conname||':'||pg_get_constraintdef(c.oid)
              FROM pg_constraint c JOIN pg_namespace n ON n.oid=c.connamespace
             WHERE n.nspname='public'
            UNION ALL
            SELECT 'idx:'||tablename||':'||indexname||':'||indexdef
              FROM pg_indexes WHERE schemaname='public'
            UNION ALL
            SELECT 'pol:'||tablename||':'||policyname||':'||cmd||':'||COALESCE(qual,'')||':'||COALESCE(with_check,'')
              FROM pg_policies WHERE schemaname='public'
            UNION ALL
            SELECT 'rls:'||relname||':'||relrowsecurity::text||':'||relforcerowsecurity::text
              FROM pg_class c JOIN pg_namespace n ON n.oid=c.relnamespace
             WHERE n.nspname='public' AND c.relkind='r'
            UNION ALL
            SELECT 'fn:'||proname||':'||pg_get_functiondef(p.oid)
              FROM pg_proc p JOIN pg_namespace n ON n.oid=p.pronamespace
             WHERE n.nspname='public'
            UNION ALL
            SELECT 'trg:'||tgname||':'||pg_get_triggerdef(t.oid)
              FROM pg_trigger t JOIN pg_class c ON c.oid=t.tgrelid
              JOIN pg_namespace n ON n.oid=c.relnamespace
             WHERE n.nspname='public' AND NOT t.tgisinternal
         ) facts
         ORDER BY fact",
    )
    .fetch_all(db.pool())
    .await
    .expect("schema facts")
}

async fn ledger(db: &PgDatabase) -> Vec<(String, String, i64)> {
    sqlx::query("SELECT owner_kind, owner_id, version FROM forge_schema_migrations ORDER BY 1,2,3")
        .fetch_all(db.pool())
        .await
        .expect("ledger")
        .into_iter()
        .map(|row| {
            (
                row.get::<String, _>("owner_kind"),
                row.get::<String, _>("owner_id"),
                row.get::<i64, _>("version"),
            )
        })
        .collect()
}

#[tokio::test]
async fn empty_database_baseline_parity_and_upgrade_gate() {
    let Some(url) = base_url() else {
        eprintln!("skipping: no test database url");
        return;
    };
    let admin = PgPool::connect(&with_database(&url, "postgres"))
        .await
        .expect("connect admin database");
    let suffix = format!("{}_{}", std::process::id(), time_nanos());
    let fresh = format!("forge_gate_fresh_{suffix}");
    let baseline = format!("forge_gate_base_{suffix}");
    let previous = format!("forge_gate_prev_{suffix}");

    reset_database(&admin, &fresh).await;
    reset_database(&admin, &baseline).await;

    let db_fresh = PgDatabase::connect(&with_database(&url, &fresh))
        .await
        .expect("connect fresh");
    database::apply(&db_fresh, database::all_module_fragments())
        .await
        .expect("fresh chain");
    database::rls::verify(&db_fresh).await.expect("fresh rls");

    let db_base = PgDatabase::connect(&with_database(&url, &baseline))
        .await
        .expect("connect baseline");
    database::apply(&db_base, database::baseline_only_fragments())
        .await
        .expect("baseline only");
    database::rls::verify(&db_base).await.expect("baseline rls");

    database::verify(&db_fresh, database::all_module_fragments())
        .await
        .expect("fresh verify");

    let facts_fresh = schema_facts(&db_fresh).await;
    let facts_base = schema_facts(&db_base).await;
    assert_eq!(
        facts_base, facts_fresh,
        "baseline shortcut drifted from the migration chain"
    );

    // N-1 upgrade half: only meaningful once a second host version exists.
    // With one release `previous_host_version()` is `None`; rerunning the
    // current chain would be an N-0 no-op, so the half is skipped.
    match database::previous_host_version() {
        Some(limit) => {
            reset_database(&admin, &previous).await;
            let db_prev = PgDatabase::connect(&with_database(&url, &previous))
                .await
                .expect("connect previous");
            database::apply_at_host(&db_prev, previous_release_fragments(), Some(limit))
                .await
                .expect("previous release");
            database::rls::verify(&db_prev).await.expect("previous rls");
            database::apply(&db_prev, database::all_module_fragments())
                .await
                .expect("upgrade to current");
            database::rls::verify(&db_prev).await.expect("upgrade rls");
            database::verify(&db_prev, database::all_module_fragments())
                .await
                .expect("upgrade verify");
            let facts_prev = schema_facts(&db_prev).await;
            assert_eq!(
                facts_prev, facts_fresh,
                "upgrade from N-1 produced a different schema"
            );
            assert_eq!(
                ledger(&db_prev).await,
                ledger(&db_fresh).await,
                "upgrade ledger differs from a fresh install"
            );
            let drop = format!("DROP DATABASE IF EXISTS \"{previous}\" WITH (FORCE)");
            let _ = sqlx::query(sqlx::AssertSqlSafe(drop)).execute(&admin).await;
        }
        None => {
            assert!(
                !database::upgrade_gate_required(),
                "FORGE_REQUIRE_UPGRADE_GATE=1 but this binary carries a single \
                 host version; publish a second host version before claiming \
                 N-1 upgrade evidence"
            );
            eprintln!(
                "note: no previous host release (single host version N); \
                 skipping the N-1 previous-database half of the gate"
            );
        }
    }

    for database in [&fresh, &baseline] {
        let drop = format!("DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)");
        let _ = sqlx::query(sqlx::AssertSqlSafe(drop)).execute(&admin).await;
    }
}

/// N-1 module fragments: every owner keeps all but its newest version
/// (v1-only owners keep v1).
fn previous_release_fragments() -> Vec<forge_admin_runtime::MigrationFragment> {
    let mut by_owner: std::collections::BTreeMap<
        String,
        Vec<forge_admin_runtime::MigrationFragment>,
    > = std::collections::BTreeMap::new();
    for fragment in database::all_module_fragments() {
        by_owner
            .entry(fragment.module_id.clone())
            .or_default()
            .push(fragment);
    }
    let mut out = Vec::new();
    for (_, mut fragments) in by_owner {
        let max = fragments
            .iter()
            .map(|fragment| fragment.local_version)
            .max()
            .unwrap_or(0);
        if max > 1 {
            fragments.retain(|fragment| fragment.local_version < max);
        }
        out.extend(fragments);
    }
    out
}

/// Facts for one table: columns, constraints and indexes. Schema qualification
/// is stripped by the caller so the migrated `public` copy and the runtime
/// `SCHEMA_SQL` copy (created in a scratch schema) are comparable; nothing else
/// is normalised.
async fn table_facts(db: &PgDatabase, schema: &str, table: &str) -> Vec<String> {
    sqlx::query_scalar::<_, String>(
        "SELECT fact FROM (
            SELECT 'col:'||column_name||':'||data_type||':'||is_nullable
                   ||':'||COALESCE(column_default,'') AS fact
              FROM information_schema.columns
             WHERE table_schema = $1 AND table_name = $2
            UNION ALL
            SELECT 'con:'||c.conname||':'||c.contype::text||':'||pg_get_constraintdef(c.oid)
              FROM pg_constraint c
              JOIN pg_class r ON r.oid = c.conrelid
              JOIN pg_namespace n ON n.oid = r.relnamespace
             WHERE n.nspname = $1 AND r.relname = $2
            UNION ALL
            SELECT 'idx:'||indexname||':'||indexdef
              FROM pg_indexes WHERE schemaname = $1 AND tablename = $2
         ) facts
         ORDER BY fact",
    )
    .bind(schema)
    .bind(table)
    .fetch_all(db.pool())
    .await
    .expect("table facts")
}

fn strip_schema(facts: Vec<String>, schema: &str) -> Vec<String> {
    let prefix = format!("{schema}.");
    facts
        .into_iter()
        .map(|fact| fact.replace(&prefix, ""))
        .collect()
}

/// Runtime `pg_catalog::SCHEMA_SQL` must equal the migrated schema for every
/// table it declares: the baseline is the authority, the scratch skeleton is
/// only a bootstrap shortcut. Drift here means a `PgCatalog::ensure_schema`
/// (test/bootstrap) database is not a faithful subset of a migrated one.
#[tokio::test]
async fn scratch_schema_sql_matches_baseline() {
    let Some(url) = base_url() else {
        eprintln!("skipping: no test database url");
        return;
    };
    let admin = PgPool::connect(&with_database(&url, "postgres"))
        .await
        .expect("connect admin database");
    let suffix = format!("{}_{}", std::process::id(), time_nanos());
    let database = format!("forge_gate_scratch_{suffix}");
    let schema = format!("scratch_{suffix}");
    reset_database(&admin, &database).await;

    let db = PgDatabase::connect(&with_database(&url, &database))
        .await
        .expect("connect scratch database");
    database::apply(&db, database::all_module_fragments())
        .await
        .expect("migrated schema");

    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE SCHEMA \"{schema}\"")))
        .execute(db.pool())
        .await
        .expect("create scratch schema");
    let sep = if url.contains('?') { '&' } else { '?' };
    let scoped = format!(
        "{}{sep}options=-csearch_path%3D{schema}",
        with_database(&url, &database)
    );
    let scratch = PgDatabase::connect(&scoped)
        .await
        .expect("connect scratch schema");
    PgCatalog::new(scratch.clone())
        .ensure_schema()
        .await
        .expect("runtime SCHEMA_SQL");

    let tables = sqlx::query_scalar::<_, String>(
        "SELECT table_name::text FROM information_schema.tables
          WHERE table_schema = $1 AND table_type = 'BASE TABLE'
          ORDER BY table_name",
    )
    .bind(&schema)
    .fetch_all(scratch.pool())
    .await
    .expect("SCHEMA_SQL tables");
    assert!(!tables.is_empty(), "runtime SCHEMA_SQL declared no tables");

    let mut drift = Vec::new();
    for table in &tables {
        let baseline = strip_schema(table_facts(&db, "public", table).await, "public");
        let runtime = strip_schema(table_facts(&scratch, &schema, table).await, &schema);
        if baseline != runtime {
            let baseline_only: Vec<&String> = baseline
                .iter()
                .filter(|fact| !runtime.contains(fact))
                .collect();
            let runtime_only: Vec<&String> = runtime
                .iter()
                .filter(|fact| !baseline.contains(fact))
                .collect();
            drift.push(format!(
                "{table}\n  migrated-only: {baseline_only:?}\n  SCHEMA_SQL-only: {runtime_only:?}"
            ));
        }
    }

    let drop = format!("DROP DATABASE IF EXISTS \"{database}\" WITH (FORCE)");
    let _ = sqlx::query(sqlx::AssertSqlSafe(drop)).execute(&admin).await;

    assert!(
        drift.is_empty(),
        "runtime SCHEMA_SQL drifted from the migrated baseline:\n{}",
        drift.join("\n")
    );
    eprintln!(
        "note: runtime SCHEMA_SQL matches the migrated baseline for {} declared table(s)",
        tables.len()
    );
}

fn time_nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0)
}
