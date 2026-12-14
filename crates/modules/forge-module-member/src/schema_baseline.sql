CREATE TABLE public.forge_member_sessions (
    token_hash text NOT NULL,
    member_id text NOT NULL,
    expires_at timestamp with time zone NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.forge_member_social_binds (
    id text NOT NULL,
    member_id text NOT NULL,
    provider text NOT NULL,
    openid text NOT NULL,
    unionid text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

CREATE TABLE public.forge_members (
    id text NOT NULL,
    tenant_id text DEFAULT 'default'::text NOT NULL,
    mobile text,
    password_hash text,
    nickname text DEFAULT ''::text NOT NULL,
    avatar text DEFAULT ''::text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL,
    updated_at timestamp with time zone DEFAULT now() NOT NULL,
    last_login_at timestamp with time zone,
    email text,
    test_only boolean DEFAULT false NOT NULL
);

ALTER TABLE ONLY public.forge_member_sessions
    ADD CONSTRAINT forge_member_sessions_pkey PRIMARY KEY (token_hash);

ALTER TABLE ONLY public.forge_member_social_binds
    ADD CONSTRAINT forge_member_social_binds_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_member_social_binds
    ADD CONSTRAINT forge_member_social_binds_provider_openid_key UNIQUE (provider, openid);

ALTER TABLE ONLY public.forge_members
    ADD CONSTRAINT forge_members_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.forge_member_sessions
    ADD CONSTRAINT forge_member_sessions_member_id_fkey FOREIGN KEY (member_id) REFERENCES public.forge_members(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.forge_member_social_binds
    ADD CONSTRAINT forge_member_social_binds_member_id_fkey FOREIGN KEY (member_id) REFERENCES public.forge_members(id) ON DELETE CASCADE;

CREATE INDEX idx_forge_member_sessions_member ON public.forge_member_sessions USING btree (member_id);

CREATE INDEX idx_forge_member_social_member ON public.forge_member_social_binds USING btree (member_id);

CREATE INDEX idx_forge_member_social_union ON public.forge_member_social_binds USING btree (unionid);

CREATE INDEX idx_forge_members_mobile ON public.forge_members USING btree (mobile);

CREATE INDEX idx_forge_members_tenant ON public.forge_members USING btree (tenant_id);

-- Uniqueness is per tenant; a member may register the same mobile/email in another tenant.
CREATE UNIQUE INDEX idx_forge_members_tenant_mobile
    ON public.forge_members USING btree (tenant_id, mobile)
    WHERE (mobile IS NOT NULL);

CREATE UNIQUE INDEX idx_forge_members_tenant_email_lower
    ON public.forge_members USING btree (tenant_id, lower(email))
    WHERE (email IS NOT NULL);
