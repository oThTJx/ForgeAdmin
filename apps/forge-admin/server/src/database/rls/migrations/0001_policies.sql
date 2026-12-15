-- contract: policies are dropped/recreated idempotently; no table data changes
DO $forge_rls$
DECLARE
    tbl record;
    exempt text[] := ARRAY[
        'forge_sessions','forge_login_logs','forge_user_tenants','forge_roles',
        'forge_api_keys','forge_members','forge_member_sessions','forge_member_social_binds',
        'forge_outbox','forge_file_upload_intents','forge_verification_challenges','forge_verification_policies',
        'forge_verification_rate_limits','forge_verification_test_messages',
        'forge_integration_connections','forge_integration_secrets',
        'integration_applications','integration_merchant_credentials',
        'integration_provider_trust_keys'
    ]::text[];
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
            )', tbl.table_name, CASE WHEN shared THEN 'TRUE' ELSE 'FALSE' END);

        -- Writes never create deployment rows from a tenant pool; only the
        -- unauthenticated audit boundary may write a NULL-tenant audit row.
        EXECUTE format(
            'CREATE POLICY forge_tenant_insert ON public.%I FOR INSERT WITH CHECK (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
                OR (%s AND tenant_id IS NULL
                    AND current_setting(''app.tenant_id'', true) = ''__no_tenant__'')
            )', tbl.table_name, CASE WHEN boundary_write THEN 'TRUE' ELSE 'FALSE' END);

        EXECUTE format(
            'CREATE POLICY forge_tenant_update ON public.%I FOR UPDATE USING (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
                OR (%s AND tenant_id IS NULL)
            ) WITH CHECK (
                current_setting(''app.platform'', true) = ''on''
                OR tenant_id = current_setting(''app.tenant_id'', true)
            )', tbl.table_name, CASE WHEN shared THEN 'TRUE' ELSE 'FALSE' END);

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
