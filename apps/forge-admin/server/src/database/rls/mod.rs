//! Row-level-security verification (ADR-031 §9, ADR-033).
//!
//! Policies are installed by the versioned post-migration owner
//! `forge.host.rls` (`rls/migrations/0001_policies.sql` installs the generic
//! set; later versions cover tenant tables created after v1 ran). Boot only
//! verifies that every tenant-owned table is classified. Every `public` table that
//! carries a `tenant_id` column is either:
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
/// construction because [`verify`] fails when an unclassified table appears.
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

/// Fail closed when a tenant-owned table lacks enforcement or policies.
pub async fn verify(db: &PgDatabase) -> Result<(), String> {
    warn_on_bypass_role(db).await;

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
    fn policy_sql_exemptions_match_the_typed_list() {
        let sql = include_str!("migrations/0001_policies.sql");
        for (name, _) in TENANT_RLS_EXEMPT {
            assert!(
                sql.contains(&format!("'{name}'")),
                "policy SQL is missing `{name}`"
            );
        }
    }
}
