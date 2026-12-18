CREATE TABLE public.messaging_campaign_recipients (
    tenant_id text NOT NULL,
    campaign_id text NOT NULL,
    user_id text NOT NULL,
    recipient_kind text DEFAULT 'operator'::text NOT NULL,
    CONSTRAINT messaging_campaign_recipients_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_campaigns (
    id text NOT NULL,
    tenant_id text NOT NULL,
    title text NOT NULL,
    body text NOT NULL,
    level text DEFAULT 'info'::text NOT NULL,
    link text,
    audience_kind text NOT NULL,
    audience_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    channels_json jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'draft'::text NOT NULL,
    created_by text,
    created_at bigint NOT NULL,
    sent_at bigint,
    idempotency_key text,
    category text DEFAULT 'announce'::text NOT NULL,
    locale text DEFAULT 'zh'::text NOT NULL,
    fanout_cursor text,
    snapshot_frozen boolean DEFAULT false NOT NULL,
    fanout_attempts integer DEFAULT 0 NOT NULL,
    fanout_updated_at bigint,
    sms_template_key text,
    sms_params_json jsonb DEFAULT '{}'::jsonb NOT NULL,
    recipient_kind text DEFAULT 'operator'::text NOT NULL,
    CONSTRAINT messaging_campaigns_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_deliveries (
    id text NOT NULL,
    tenant_id text NOT NULL,
    campaign_id text,
    notification_id text,
    user_id text NOT NULL,
    channel text NOT NULL,
    address text,
    status text DEFAULT 'pending'::text NOT NULL,
    error text,
    attempts integer DEFAULT 0 NOT NULL,
    updated_at bigint NOT NULL,
    title text,
    body text,
    payload_json jsonb,
    provider text,
    provider_message_id text,
    error_class text,
    next_attempt_at bigint,
    lease_until bigint,
    recipient_kind text DEFAULT 'operator'::text NOT NULL,
    CONSTRAINT messaging_deliveries_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_idempotency (
    tenant_id text NOT NULL,
    scope text NOT NULL,
    key text NOT NULL,
    subject_id text DEFAULT ''::text NOT NULL,
    payload_hash text NOT NULL,
    created_at bigint NOT NULL,
    CONSTRAINT messaging_idempotency_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_optouts (
    tenant_id text NOT NULL,
    user_id text NOT NULL,
    channel text NOT NULL,
    source text NOT NULL,
    created_at bigint NOT NULL,
    recipient_kind text DEFAULT 'operator'::text NOT NULL,
    CONSTRAINT messaging_optouts_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_preferences (
    tenant_id text NOT NULL,
    recipient_kind text NOT NULL,
    recipient_id text NOT NULL,
    category text NOT NULL,
    channel text NOT NULL,
    state text NOT NULL,
    updated_at bigint NOT NULL,
    CONSTRAINT messaging_preferences_state_check CHECK ((state = ANY (ARRAY['allowed'::text, 'denied'::text]))),
    CONSTRAINT messaging_preferences_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_suppressions (
    id text NOT NULL,
    tenant_id text NOT NULL,
    channel text NOT NULL,
    address text NOT NULL,
    reason text,
    created_by text,
    created_at bigint NOT NULL,
    source text DEFAULT 'admin'::text NOT NULL,
    CONSTRAINT messaging_suppressions_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE TABLE public.messaging_templates (
    id text NOT NULL,
    tenant_id text NOT NULL,
    template_key text NOT NULL,
    channel text NOT NULL,
    locale text NOT NULL,
    category text NOT NULL,
    intent text NOT NULL,
    subject text,
    text_body text DEFAULT ''::text NOT NULL,
    html_body text,
    variables jsonb DEFAULT '[]'::jsonb NOT NULL,
    sms_mapping jsonb,
    enabled boolean DEFAULT true NOT NULL,
    version integer DEFAULT 1 NOT NULL,
    updated_by text,
    updated_at bigint DEFAULT (EXTRACT(epoch FROM now()))::bigint NOT NULL,
    created_at bigint DEFAULT (EXTRACT(epoch FROM now()))::bigint NOT NULL,
    CONSTRAINT messaging_templates_channel_check CHECK ((channel = ANY (ARRAY['email'::text, 'sms'::text]))),
    CONSTRAINT messaging_templates_intent_check CHECK ((intent = ANY (ARRAY['transactional'::text, 'marketing'::text]))),
    CONSTRAINT messaging_templates_locale_check CHECK ((locale = ANY (ARRAY['zh'::text, 'en'::text]))),
    CONSTRAINT messaging_templates_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

ALTER TABLE ONLY public.messaging_campaign_recipients
    ADD CONSTRAINT messaging_campaign_recipients_pkey PRIMARY KEY (tenant_id, campaign_id, recipient_kind, user_id);

ALTER TABLE ONLY public.messaging_campaigns
    ADD CONSTRAINT messaging_campaigns_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.messaging_deliveries
    ADD CONSTRAINT messaging_deliveries_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.messaging_idempotency
    ADD CONSTRAINT messaging_idempotency_pkey PRIMARY KEY (tenant_id, scope, key);

ALTER TABLE ONLY public.messaging_optouts
    ADD CONSTRAINT messaging_optouts_pkey PRIMARY KEY (tenant_id, recipient_kind, user_id, channel);

ALTER TABLE ONLY public.messaging_preferences
    ADD CONSTRAINT messaging_preferences_pkey PRIMARY KEY (tenant_id, recipient_kind, recipient_id, category, channel);

ALTER TABLE ONLY public.messaging_suppressions
    ADD CONSTRAINT messaging_suppressions_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.messaging_templates
    ADD CONSTRAINT messaging_templates_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.messaging_templates
    ADD CONSTRAINT messaging_templates_tenant_key_channel_locale_key UNIQUE (tenant_id, template_key, channel, locale);

CREATE INDEX messaging_campaigns_created_idx ON public.messaging_campaigns USING btree (created_at DESC);

CREATE UNIQUE INDEX messaging_campaigns_idem_idx ON public.messaging_campaigns USING btree (tenant_id, idempotency_key) WHERE (idempotency_key IS NOT NULL);

CREATE INDEX messaging_campaigns_status_idx ON public.messaging_campaigns USING btree (status, created_at DESC);

CREATE INDEX messaging_deliveries_campaign_idx ON public.messaging_deliveries USING btree (campaign_id);

CREATE INDEX messaging_deliveries_due_idx ON public.messaging_deliveries USING btree (status, next_attempt_at, attempts) WHERE (status = 'pending'::text);

CREATE INDEX messaging_deliveries_kind_status_idx ON public.messaging_deliveries USING btree (recipient_kind, campaign_id, status);

CREATE INDEX messaging_deliveries_lease_idx ON public.messaging_deliveries USING btree (status, lease_until) WHERE (status = 'sending'::text);

CREATE UNIQUE INDEX messaging_deliveries_scope_idx ON public.messaging_deliveries USING btree (campaign_id, recipient_kind, user_id, channel) WHERE (campaign_id IS NOT NULL);

CREATE INDEX messaging_deliveries_status_idx ON public.messaging_deliveries USING btree (status, updated_at);

CREATE UNIQUE INDEX messaging_suppressions_addr_idx ON public.messaging_suppressions USING btree (tenant_id, channel, address);
