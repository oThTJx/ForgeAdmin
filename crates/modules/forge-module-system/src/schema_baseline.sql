CREATE TABLE public.forge_api_keys (
    id text NOT NULL,
    actor text NOT NULL,
    prefix text NOT NULL,
    secret_hash text NOT NULL,
    scopes jsonb DEFAULT '[]'::jsonb NOT NULL,
    tenant_scope text DEFAULT 'global'::text NOT NULL,
    tenant_id text,
    expires_at_unix bigint,
    revoked boolean DEFAULT false NOT NULL,
    last_used_at_unix bigint,
    created_at_unix bigint NOT NULL,
    CONSTRAINT forge_api_keys_tenant_check CHECK (
        (tenant_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text)
        OR (tenant_scope = ANY (ARRAY['global'::text, 'single_tenant'::text]) AND tenant_id IS NULL)
    )
);

CREATE TABLE public.forge_mfa_pending (
    token text NOT NULL,
    user_id text NOT NULL,
    client_ip text,
    factors jsonb DEFAULT '[]'::jsonb NOT NULL,
    expires_at_unix bigint NOT NULL
);

CREATE TABLE public.forge_user_mfa (
    user_id text NOT NULL,
    totp_ciphertext bytea NOT NULL,
    last_timestep bigint,
    recovery_hashes jsonb DEFAULT '[]'::jsonb NOT NULL,
    enabled_at_unix bigint NOT NULL,
    confirmed boolean DEFAULT false NOT NULL
);

CREATE TABLE public.forge_webauthn_credentials (
    id text NOT NULL,
    user_id text NOT NULL,
    public_key bytea NOT NULL,
    sign_count bigint DEFAULT 0 NOT NULL,
    origin text NOT NULL,
    revoked boolean DEFAULT false NOT NULL,
    created_at_unix bigint NOT NULL
);

-- ADR-030 §4.2: application grants. `deployment` rows carry no tenant
-- (NULL), `tenant` rows always name a real id (never an empty-string sentinel).
CREATE TABLE public.forge_user_apps (
    user_id text NOT NULL,
    app_key text NOT NULL,
    scope text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint NOT NULL,
    CONSTRAINT forge_user_apps_scope_check CHECK ((scope = ANY (ARRAY['deployment'::text, 'tenant'::text]))),
    CONSTRAINT forge_user_apps_scope_tenant_check CHECK (
        ((scope = 'deployment'::text) AND (tenant_id IS NULL))
        OR ((scope = 'tenant'::text) AND (tenant_id IS NOT NULL) AND (tenant_id <> ''::text))
    )
);

ALTER TABLE ONLY public.forge_user_apps
    ADD CONSTRAINT forge_user_apps_grant_uniq
    UNIQUE NULLS NOT DISTINCT (scope, tenant_id, user_id, app_key);

CREATE INDEX forge_user_apps_user_idx ON public.forge_user_apps USING btree (user_id);

CREATE INDEX forge_user_apps_tenant_idx ON public.forge_user_apps USING btree (tenant_id);

ALTER TABLE ONLY public.forge_api_keys
    ADD CONSTRAINT forge_api_keys_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_api_keys
    ADD CONSTRAINT forge_api_keys_prefix_key UNIQUE (prefix);

ALTER TABLE ONLY public.forge_mfa_pending
    ADD CONSTRAINT forge_mfa_pending_pkey PRIMARY KEY (token);

ALTER TABLE ONLY public.forge_user_mfa
    ADD CONSTRAINT forge_user_mfa_pkey PRIMARY KEY (user_id);

ALTER TABLE ONLY public.forge_webauthn_credentials
    ADD CONSTRAINT forge_webauthn_credentials_pkey PRIMARY KEY (id);

CREATE INDEX forge_api_keys_actor_idx ON public.forge_api_keys USING btree (actor);

CREATE INDEX forge_api_keys_tenant_idx ON public.forge_api_keys USING btree (tenant_id)
    WHERE tenant_id IS NOT NULL;

CREATE INDEX forge_webauthn_user_idx ON public.forge_webauthn_credentials USING btree (user_id);
