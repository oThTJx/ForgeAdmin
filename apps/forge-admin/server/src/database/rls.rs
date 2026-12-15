//! Row-level-security installer (ADR-031 §9).
//!
//! Applied once after every migration. Every `public` table that carries a
//! `tenant_id` column is either:
//!
//! * enforced with `FORCE ROW LEVEL SECURITY` + four policies, or
//! * listed in [`TENANT_RLS_EXEMPT`] with a boundary reason.
//!
//! The post-install gate fails closed: a new tenant-owned table that is not
//! classified aborts boot instead of silently shipping without isolation.

use forge_data_postgres::PgDatabase;
use sqlx::Row;

/// Tables that carry `tenant_id` but are deliberately not RLS-enforced.
///
/// These are the tenant-**resolution** boundary: their lookups run before a
/// request has a tenant context (login, member token, API key, public webhook
/// binding), or they are cross-tenant infrastructure whose envelope already
/// carries the tenant. Each entry states its reason; the list is exhaustive by
/// construction because [`apply`] fails when an unclassified table appears.
pub const TENANT_RLS_EXEMPT: &[(&str, &str)] = &[
    (
        "forge_sessions",
        "session token lookup precedes tenant binding (login/refresh)",
    ),
    (
        "forge_login_logs",
        "written during login before a tenant context exists",
    ),
    (
        "forge_user_tenants",
        "membership resolution runs across tenants at login",
    ),
    (
        "forge_roles",
        "login materializes permissions from all memberships before tenant selection",
    ),
    (
        "forge_api_keys",
        "API key authentication precedes tenant binding",
    ),
    (
        "forge_members",
        "member Bearer token resolution precedes tenant context",
    ),
    (
        "forge_member_sessions",
        "member session resolution precedes tenant context",
    ),
    (
        "forge_member_social_binds",
        "social login resolution precedes tenant context",
    ),
    (
        "forge_outbox",
        "relay claims across tenants; EventEnvelope carries TenantScope",
    ),
    (
        "forge_file_upload_intents",
        "public signed upload token resolves the intent before tenant context exists",
    ),
    (
        "forge_verification_challenges",
        "public verification callbacks resolve tenant from the challenge token",
    ),
    (
        "forge_verification_policies",
        "deployment verification config is read while resolving a challenge",
    ),
    (
        "forge_verification_rate_limits",
        "rate limiting runs on the unauthenticated public boundary",
    ),
    (
        "forge_verification_test_messages",
        "written by operator verification tooling on the boundary path",
    ),
    (
        "forge_integration_connections",
        "provider credentials are deployment/tenant config applied at boot",
    ),
    (
        "forge_integration_secrets",
        "provider secrets are resolved at boot for every tenant",
    ),
    (
        "integration_applications",
        "merchant application lookup precedes webhook tenant resolution",
    ),
    (
        "integration_merchant_credentials",
        "merchant credential lookup precedes webhook tenant resolution",
    ),
    (
        "integration_provider_trust_keys",
        "provider trust keys are deployment-level webhook material",
    ),
];

const EXEMPT_SQL_ARRAY: &str = "ARRAY[\
'forge_sessions','forge_login_logs','forge_user_tenants','forge_roles',\
'forge_api_keys','forge_members','forge_member_sessions','forge_member_social_binds',\
'forge_outbox','forge_file_upload_intents','forge_verification_challenges','forge_verification_policies',\
'forge_verification_rate_limits','forge_verification_test_messages',\
'forge_integration_connections','forge_integration_secrets',\
'integration_applications','integration_merchant_credentials',\
'integration_provider_trust_keys']::text[]";

const INSTALL_SQL: &str = r#"
DO $forge_rls$
DECLARE
    tbl record;
    exempt text[] := EXEMPT_ARRAY;
BEGIN
    -- Serialize multi-replica boot so policy drop/create cannot interleave.
    PERFORM pg_advisory_xact_lock(hashtext('forge_tenant_rls_install'));
    FOR tbl IN
        SELECT table_name
        FROM information_schema.columns
        WHERE table_schema = 'public' AND column_name = 'tenant_id'
        ORDER BY table_name
    LOOP
        IF tbl.table_name = ANY(exempt) THEN
            CONTINUE;
        END IF;

        -- Only tables with intentional deployment-scoped rows share their
        -- tenant_id IS NULL rows with tenant and no-tenant readers. Platform
        -- audit rows, for example, stay platform-only.
        DECLARE
            shared boolean := tbl.table_name = ANY(ARRAY[
                'forge_settings', 'forge_user_apps', 'cms_content',
                'forge_ai_route', 'forge_ai_route_target', 'forge_kb_docs'
            ]::text[]);
            -- Audit rows are written by public login/registration flows before a
            -- tenant context exists; only that boundary may insert platform rows.
            boundary_write boolean := tbl.table_name = 'forge_audit';
        BEGIN
        EXECUTE format('ALTER TABLE public.%I ENABLE ROW LEVEL SECURITY', tbl.table_name);
        EXECUTE format('ALTER TABLE public.%I FORCE ROW LEVEL SECURITY', tbl.table_name);

        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_select ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_insert ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_update ON public.%I', tbl.table_name);
        EXECUTE format('DROP POLICY IF EXISTS forge_tenant_delete ON public.%I', tbl.table_name);

        -- Platform callers see everything; tenant callers see their rows and,
        -- for shared tables only, deployment rows (tenant_id IS NULL).
        EXECUTE format(
            'CREATE POLICY forge_tenant_select ON public.%I FOR SELECT USING (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
                OR (%s AND tenant_id IS NULL)
            )', tbl.table_name, shared);

        -- Writes never create deployment rows from a tenant pool; only the
        -- unauthenticated audit boundary may write a NULL-tenant audit row.
        EXECUTE format(
            'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
                OR (%s AND tenant_id IS NULL
                    AND current_setting(''app.tenant_id'', true) = ''__no_tenant__'')
            )', tbl.table_name, boundary_write);

        EXECUTE format(
            'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
                OR (%s AND tenant_id IS NULL)
            ) WITH CHECK (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
            )', tbl.table_name, shared);

        -- DELETE can never remove a shared deployment row from a tenant pool.
        EXECUTE format(
            'CREATE POLICY forge_tenant_delete ON public.%I FOR DELETE USING (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
            )', tbl.table_name);
        END;
    END LOOP;
END
$forge_rls$;
"#;

/// Install RLS policies and verify every tenant-owned table is classified.
pub async fn apply(db: &PgDatabase) -> Result<(), String> {
    let sql = INSTALL_SQL.replace("EXEMPT_ARRAY", EXEMPT_SQL_ARRAY);
    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
        .execute(db.pool())
        .await
        .map_err(|error| format!("install tenant RLS policies: {error}"))?;
    verify(db).await?;
    warn_on_bypass_role(db).await;
    Ok(())
}

/// Fail closed when a tenant-owned table lacks enforcement or policies.
pub async fn verify(db: &PgDatabase) -> Result<(), String> {
    let rows = sqlx::query(
        r#"
        SELECT c.relname AS table_name,
               c.relrowsecurity AS row_security,
               c.relforcerowsecurity AS force_row_security,
               (SELECT count(*) FROM pg_policies p
                 WHERE p.schemaname = 'public' AND p.tablename = c.relname
                   AND p.policyname LIKE 'forge_tenant_%') AS policy_count
        FROM pg_class c
        JOIN pg_namespace n ON n.oid = c.relnamespace
        WHERE n.nspname = 'public'
          AND c.relkind = 'r'
          AND EXISTS (
              SELECT 1 FROM information_schema.columns col
              WHERE col.table_schema = 'public'
                AND col.table_name = c.relname
                AND col.column_name = 'tenant_id'
          )
        ORDER BY c.relname
        "#,
    )
    .fetch_all(db.pool())
    .await
    .map_err(|error| format!("verify tenant RLS policies: {error}"))?;

    let exempt: Vec<&str> = TENANT_RLS_EXEMPT.iter().map(|(name, _)| *name).collect();
    let mut problems = Vec::new();
    for row in rows {
        let table: String = row.get("table_name");
        if exempt.contains(&table.as_str()) {
            continue;
        }
        let enabled: bool = row.get("row_security");
        let forced: bool = row.get("force_row_security");
        let policies: i64 = row.get("policy_count");
        if !enabled || !forced || policies < 4 {
            problems.push(format!(
                "{table} (enabled={enabled}, forced={forced}, policies={policies})"
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "tenant-owned tables without row-level security: {}",
            problems.join(", ")
        ))
    }
}

async fn warn_on_bypass_role(db: &PgDatabase) {
    let row = sqlx::query(
        "SELECT r.rolsuper, r.rolbypassrls FROM pg_roles r WHERE r.rolname = current_user",
    )
    .fetch_optional(db.pool())
    .await;
    if let Ok(Some(row)) = row {
        let superuser: bool = row.get("rolsuper");
        let bypass: bool = row.get("rolbypassrls");
        if superuser || bypass {
            tracing::warn!(
                superuser,
                bypass_rls = bypass,
                "request DB role bypasses RLS; tenant isolation relies on application filters"
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TENANT_RLS_EXEMPT;

    #[test]
    fn exemptions_have_reasons_and_no_duplicates() {
        let mut seen = std::collections::BTreeSet::new();
        for (name, reason) in TENANT_RLS_EXEMPT {
            assert!(seen.insert(*name), "duplicate exemption `{name}`");
            assert!(!reason.trim().is_empty(), "missing reason for `{name}`");
        }
    }

    #[test]
    fn exempt_sql_array_matches_the_typed_list() {
        for (name, _) in TENANT_RLS_EXEMPT {
            assert!(
                super::EXEMPT_SQL_ARRAY.contains(&format!("'{name}'")),
                "EXEMPT_SQL_ARRAY is missing `{name}`"
            );
        }
    }
}
