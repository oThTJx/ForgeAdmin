CREATE TABLE public.forge_integration_connections (
    id text NOT NULL,
    data_scope text DEFAULT 'deployment'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    provider_key text NOT NULL,
    kind text NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    config_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    status text DEFAULT 'unknown'::text NOT NULL,
    source text DEFAULT 'db'::text NOT NULL,
    last_probe_at timestamp with time zone,
    last_probe_error text,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    last_secret_rotated_at timestamp with time zone,
    CONSTRAINT forge_integration_connections_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT forge_integration_connections_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.forge_integration_secrets (
    connection_id text NOT NULL,
    field_key text NOT NULL,
    ciphertext bytea NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.forge_verification_challenges (
    channel text NOT NULL,
    destination_key text NOT NULL,
    code_hash text NOT NULL,
    attempts smallint DEFAULT 0 NOT NULL,
    delivery_mode text NOT NULL,
    provider_request_id text,
    last_sent_at timestamp with time zone NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT forge_verification_challenges_channel_check CHECK ((channel = ANY (ARRAY['email'::text, 'sms'::text]))),
    CONSTRAINT forge_verification_challenges_delivery_mode_check CHECK ((delivery_mode = ANY (ARRAY['live'::text, 'test'::text])))
);

CREATE TABLE public.forge_verification_policies (
    channel text NOT NULL,
    test_mode boolean DEFAULT false NOT NULL,
    test_recipients text[] DEFAULT '{}'::text[] NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT forge_verification_policies_channel_check CHECK ((channel = ANY (ARRAY['email'::text, 'sms'::text])))
);

CREATE TABLE public.forge_verification_rate_limits (
    scope_key text NOT NULL,
    window_started_at timestamp with time zone NOT NULL,
    count integer NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.forge_verification_test_messages (
    id text NOT NULL,
    challenge_key text NOT NULL,
    channel text NOT NULL,
    destination_masked text NOT NULL,
    code_ciphertext bytea NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    revealed_at timestamp with time zone,
    revealed_by text,
    CONSTRAINT forge_verification_test_messages_channel_check CHECK ((channel = ANY (ARRAY['email'::text, 'sms'::text])))
);

CREATE TABLE public.integration_applications (
    id text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    connection_id text NOT NULL,
    provider text NOT NULL,
    app_type text NOT NULL,
    app_id text NOT NULL,
    display_name text NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    config_version bigint DEFAULT 1 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT integration_applications_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT integration_applications_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.integration_merchant_credentials (
    id text NOT NULL,
    data_scope text DEFAULT 'tenant'::text NOT NULL,
    tenant_id text,
    tenant_product_id text,
    connection_id text NOT NULL,
    provider text NOT NULL,
    merchant_id text NOT NULL,
    display_name text NOT NULL,
    enabled boolean DEFAULT false NOT NULL,
    config_version bigint DEFAULT 1 NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT integration_merchant_credentials_data_scope_check CHECK ((data_scope = ANY (ARRAY['deployment'::text, 'tenant'::text, 'tenant_product'::text]))),
    CONSTRAINT integration_merchant_credentials_scope_tenant_check CHECK (((data_scope = 'deployment'::text AND tenant_id IS NULL AND tenant_product_id IS NULL) OR (data_scope = 'tenant'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NULL) OR (data_scope = 'tenant_product'::text AND tenant_id IS NOT NULL AND tenant_id <> ''::text AND tenant_product_id IS NOT NULL AND tenant_product_id <> ''::text)))
);

CREATE TABLE public.integration_provider_trust_keys (
    id text NOT NULL,
    provider text NOT NULL,
    scope text NOT NULL,
    scope_id text,
    key_id text NOT NULL,
    secret_ref text NOT NULL,
    valid_from timestamp with time zone DEFAULT now() NOT NULL,
    valid_until timestamp with time zone,
    enabled boolean DEFAULT false NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    CONSTRAINT integration_provider_trust_keys_check CHECK (((scope = 'provider'::text) OR (scope_id IS NOT NULL))),
    CONSTRAINT integration_provider_trust_keys_scope_check CHECK ((scope = ANY (ARRAY['provider'::text, 'application'::text, 'merchant'::text])))
);

ALTER TABLE ONLY public.forge_integration_connections
    ADD CONSTRAINT forge_integration_connections_pkey PRIMARY KEY (id);

CREATE UNIQUE INDEX forge_integration_connections_deployment_provider_uidx
    ON public.forge_integration_connections USING btree (provider_key)
    WHERE (data_scope = 'deployment'::text);

CREATE UNIQUE INDEX forge_integration_connections_tenant_provider_uidx
    ON public.forge_integration_connections USING btree (tenant_id, provider_key)
    WHERE (data_scope = 'tenant'::text);

CREATE UNIQUE INDEX forge_integration_connections_tenant_product_provider_uidx
    ON public.forge_integration_connections USING btree (tenant_product_id, provider_key)
    WHERE (data_scope = 'tenant_product'::text);

ALTER TABLE ONLY public.forge_integration_secrets
    ADD CONSTRAINT forge_integration_secrets_pkey PRIMARY KEY (connection_id, field_key);

ALTER TABLE ONLY public.forge_verification_challenges
    ADD CONSTRAINT forge_verification_challenges_pkey PRIMARY KEY (channel, destination_key);

ALTER TABLE ONLY public.forge_verification_policies
    ADD CONSTRAINT forge_verification_policies_pkey PRIMARY KEY (channel);

ALTER TABLE ONLY public.forge_verification_rate_limits
    ADD CONSTRAINT forge_verification_rate_limits_pkey PRIMARY KEY (scope_key);

ALTER TABLE ONLY public.forge_verification_test_messages
    ADD CONSTRAINT forge_verification_test_messages_challenge_key_key UNIQUE (challenge_key);

ALTER TABLE ONLY public.forge_verification_test_messages
    ADD CONSTRAINT forge_verification_test_messages_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.integration_applications
    ADD CONSTRAINT integration_applications_connection_id_key UNIQUE (connection_id);

ALTER TABLE ONLY public.integration_applications
    ADD CONSTRAINT integration_applications_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.integration_applications
    ADD CONSTRAINT integration_applications_provider_app_type_app_id_key UNIQUE (provider, app_type, app_id);

ALTER TABLE ONLY public.integration_merchant_credentials
    ADD CONSTRAINT integration_merchant_credentials_connection_id_key UNIQUE (connection_id);

ALTER TABLE ONLY public.integration_merchant_credentials
    ADD CONSTRAINT integration_merchant_credentials_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.integration_merchant_credentials
    ADD CONSTRAINT integration_merchant_credentials_provider_merchant_id_key UNIQUE (provider, merchant_id);

ALTER TABLE ONLY public.integration_provider_trust_keys
    ADD CONSTRAINT integration_provider_trust_keys_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_integration_secrets
    ADD CONSTRAINT forge_integration_secrets_connection_id_fkey FOREIGN KEY (connection_id) REFERENCES public.forge_integration_connections(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.integration_applications
    ADD CONSTRAINT integration_applications_connection_id_fkey FOREIGN KEY (connection_id) REFERENCES public.forge_integration_connections(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.integration_merchant_credentials
    ADD CONSTRAINT integration_merchant_credentials_connection_id_fkey FOREIGN KEY (connection_id) REFERENCES public.forge_integration_connections(id) ON DELETE RESTRICT;

CREATE INDEX idx_forge_integ_conn_kind ON public.forge_integration_connections USING btree (kind);

CREATE INDEX idx_forge_verification_challenges_exp ON public.forge_verification_challenges USING btree (expires_at);

CREATE INDEX idx_forge_verification_test_messages_exp ON public.forge_verification_test_messages USING btree (expires_at);

CREATE INDEX integration_applications_tenant_provider_idx ON public.integration_applications USING btree (tenant_id, provider, enabled);

CREATE INDEX integration_applications_tenant_product_provider_idx ON public.integration_applications USING btree (tenant_product_id, provider, enabled)
    WHERE (tenant_product_id IS NOT NULL);

CREATE INDEX integration_merchant_credentials_tenant_provider_idx ON public.integration_merchant_credentials USING btree (tenant_id, provider, enabled);

CREATE INDEX integration_merchant_credentials_tenant_product_provider_idx ON public.integration_merchant_credentials USING btree (tenant_product_id, provider, enabled)
    WHERE (tenant_product_id IS NOT NULL);

CREATE UNIQUE INDEX integration_provider_trust_keys_identity_idx ON public.integration_provider_trust_keys USING btree (provider, scope, COALESCE(scope_id, ''::text), key_id);

CREATE INDEX integration_provider_trust_keys_lookup_idx ON public.integration_provider_trust_keys USING btree (provider, enabled, valid_from, valid_until);

-- Durable ciphertext for platform secrets (AI credentials, integration keys).
-- Values are opaque sealed bytes: the host wraps this store in the AEAD
-- envelope, so rows never contain plaintext.
CREATE TABLE IF NOT EXISTS public.forge_platform_secrets (
    path text NOT NULL PRIMARY KEY,
    ciphertext bytea NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL
);
