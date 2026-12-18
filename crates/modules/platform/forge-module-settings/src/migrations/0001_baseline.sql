-- Settings baseline (2026-12-18): three explicit scopes
-- (deployment/platform | tenant | tenant_product), no implicit cross-scope fallback.

CREATE TABLE public.forge_settings (
    id text NOT NULL,
    scope text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    key text NOT NULL,
    value jsonb DEFAULT 'null'::jsonb NOT NULL,
    remark text,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT forge_settings_scope_check CHECK (
        scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text])
    ),
    CONSTRAINT forge_settings_scope_tenant_check CHECK (
        (scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL)
        OR (scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL)
        OR (
            scope = 'tenant_product'::text
            AND tenant_id IS NOT NULL AND tenant_id <> ''::text
            AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text
        )
    )
);

ALTER TABLE ONLY public.forge_settings
    ADD CONSTRAINT forge_settings_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_settings
    ADD CONSTRAINT forge_settings_scope_tenant_key_uniq UNIQUE NULLS NOT DISTINCT (scope, tenant_id, tenant_product_id, key);

CREATE INDEX forge_settings_key_idx ON public.forge_settings USING btree (key);
CREATE INDEX forge_settings_tenant_idx ON public.forge_settings USING btree (tenant_id);
CREATE INDEX forge_settings_tenant_product_idx ON public.forge_settings USING btree (tenant_product_id)
    WHERE tenant_product_id IS NOT NULL;

-- DB-backed revision authority for multi-replica hosts (independent of the
-- system dictionary revision).
CREATE TABLE public.forge_settings_revision (
    id text NOT NULL,
    revision bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL
);

ALTER TABLE ONLY public.forge_settings_revision
    ADD CONSTRAINT forge_settings_revision_pkey PRIMARY KEY (id);

INSERT INTO public.forge_settings_revision (id, revision, updated_at_unix_ms)
VALUES ('settings', 0, 0)
ON CONFLICT (id) DO NOTHING;
