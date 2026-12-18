CREATE TABLE public.distribution_rule (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text,
    enabled boolean DEFAULT false NOT NULL,
    commission_mode text DEFAULT 'percent'::text NOT NULL,
    first_bps integer DEFAULT 1000 NOT NULL,
    second_bps integer DEFAULT 500 NOT NULL,
    first_cents bigint DEFAULT 0 NOT NULL,
    second_cents bigint DEFAULT 0 NOT NULL,
    self_purchase_enabled boolean DEFAULT false NOT NULL,
    self_bps integer DEFAULT 0 NOT NULL,
    self_cents bigint DEFAULT 0 NOT NULL,
    invite_reward_cents bigint DEFAULT 0 NOT NULL,
    region_bps integer DEFAULT 0 NOT NULL,
    region_cents bigint DEFAULT 0 NOT NULL,
    max_depth integer DEFAULT 3 NOT NULL,
    frozen_days bigint DEFAULT 7 NOT NULL,
    min_withdraw_cents bigint DEFAULT 1000 NOT NULL,
    withdraw_fee_bps integer DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_rule_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_rule_mode_check CHECK ((commission_mode = ANY (ARRAY['percent'::text, 'fixed'::text]))),
    CONSTRAINT distribution_rule_bps_check CHECK (
        (first_bps >= 0 AND first_bps <= 10000)
        AND (second_bps >= 0 AND second_bps <= 10000)
        AND (self_bps >= 0 AND self_bps <= 10000)
    ),
    CONSTRAINT distribution_rule_cents_check CHECK (
        (first_cents >= 0) AND (second_cents >= 0)
        AND (self_cents >= 0) AND (invite_reward_cents >= 0)
        AND (region_cents >= 0) AND (region_bps >= 0 AND region_bps <= 10000)
    ),
    CONSTRAINT distribution_rule_depth_check CHECK ((max_depth >= 1 AND max_depth <= 3))
);

CREATE UNIQUE INDEX distribution_rule_tenant_uniq
    ON public.distribution_rule USING btree (tenant_product_id, COALESCE(tenant_id, ''::text));

CREATE TABLE public.distribution_level (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    name text NOT NULL,
    rank integer NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    is_default boolean DEFAULT false NOT NULL,
    first_bps integer,
    second_bps integer,
    first_cents bigint,
    second_cents bigint,
    self_bps integer,
    self_cents bigint,
    invite_reward_cents bigint,
    min_commission_cents bigint,
    min_team_sales_cents bigint,
    min_direct_invites integer,
    min_team_size integer,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_level_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_level_rank_check CHECK ((rank >= 1 AND rank <= 10)),
    CONSTRAINT distribution_level_bps_check CHECK (
        ((first_bps IS NULL) OR ((first_bps >= 0) AND (first_bps <= 10000)))
        AND ((second_bps IS NULL) OR ((second_bps >= 0) AND (second_bps <= 10000)))
        AND ((self_bps IS NULL) OR ((self_bps >= 0) AND (self_bps <= 10000)))
    ),
    CONSTRAINT distribution_level_cents_check CHECK (
        ((first_cents IS NULL) OR (first_cents >= 0))
        AND ((second_cents IS NULL) OR (second_cents >= 0))
        AND ((self_cents IS NULL) OR (self_cents >= 0))
        AND ((invite_reward_cents IS NULL) OR (invite_reward_cents >= 0))
    ),
    CONSTRAINT distribution_level_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE UNIQUE INDEX distribution_level_rank_uniq
    ON public.distribution_level USING btree (tenant_id, tenant_product_id, rank);
CREATE INDEX distribution_level_default_idx
    ON public.distribution_level USING btree (tenant_id, is_default);

CREATE TABLE public.distribution_region_agent (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    region_level text NOT NULL,
    region_code text NOT NULL,
    member_id text NOT NULL,
    enabled boolean DEFAULT true NOT NULL,
    mode text,
    bps integer,
    cents bigint,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_region_agent_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_region_agent_level_check CHECK ((region_level = ANY (ARRAY['province'::text, 'city'::text, 'district'::text]))),
    CONSTRAINT distribution_region_agent_mode_check CHECK ((mode IS NULL OR mode = ANY (ARRAY['percent'::text, 'fixed'::text]))),
    CONSTRAINT distribution_region_agent_bps_check CHECK (((bps IS NULL) OR ((bps >= 0) AND (bps <= 10000)))),
    CONSTRAINT distribution_region_agent_cents_check CHECK (((cents IS NULL) OR (cents >= 0))),
    CONSTRAINT distribution_region_agent_code_nonempty CHECK ((region_code <> ''::text)),
    CONSTRAINT distribution_region_agent_tenant_nonempty CHECK ((tenant_id <> ''::text))
);

CREATE UNIQUE INDEX distribution_region_agent_uniq
    ON public.distribution_region_agent USING btree (tenant_id, tenant_product_id, region_level, region_code);
CREATE INDEX distribution_region_agent_member_idx
    ON public.distribution_region_agent USING btree (tenant_id, member_id);

CREATE TABLE public.distribution_member (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    invite_code text NOT NULL,
    inviter_id text,
    depth integer DEFAULT 1 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    level_id text,
    level_manual boolean DEFAULT false NOT NULL,
    level_changed_at_unix_ms bigint DEFAULT 0 NOT NULL,
    joined_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_member_pkey PRIMARY KEY (tenant_id, tenant_product_id, member_id),
    CONSTRAINT distribution_member_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT distribution_member_depth_check CHECK ((depth >= 1 AND depth <= 3))
);

CREATE UNIQUE INDEX distribution_member_invite_uniq
    ON public.distribution_member USING btree (tenant_id, tenant_product_id, invite_code);
CREATE INDEX distribution_member_inviter_idx
    ON public.distribution_member USING btree (tenant_id, inviter_id);
CREATE INDEX distribution_member_level_idx
    ON public.distribution_member USING btree (tenant_id, level_id);

CREATE TABLE public.distribution_account (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    frozen_cents bigint DEFAULT 0 NOT NULL,
    available_cents bigint DEFAULT 0 NOT NULL,
    withdrawn_cents bigint DEFAULT 0 NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_account_pkey PRIMARY KEY (tenant_id, tenant_product_id, member_id)
);

CREATE TABLE public.distribution_catalog_rule (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    source_module text NOT NULL,
    subject_kind text NOT NULL,
    subject_id text NOT NULL,
    level_id text,
    enabled boolean DEFAULT true NOT NULL,
    mode text DEFAULT 'inherit'::text NOT NULL,
    first_bps integer,
    second_bps integer,
    first_cents bigint,
    second_cents bigint,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_catalog_rule_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_catalog_rule_kind_check CHECK ((subject_kind = ANY (ARRAY['product'::text, 'sku'::text]))),
    CONSTRAINT distribution_catalog_rule_mode_check CHECK ((mode = ANY (ARRAY['inherit'::text, 'percent'::text, 'fixed'::text]))),
    CONSTRAINT distribution_catalog_rule_bps_check CHECK (
        ((first_bps IS NULL) OR ((first_bps >= 0) AND (first_bps <= 10000)))
        AND ((second_bps IS NULL) OR ((second_bps >= 0) AND (second_bps <= 10000)))
    ),
    CONSTRAINT distribution_catalog_rule_cents_check CHECK (
        ((first_cents IS NULL) OR (first_cents >= 0))
        AND ((second_cents IS NULL) OR (second_cents >= 0))
    ),
    CONSTRAINT distribution_catalog_rule_tenant_nonempty CHECK ((tenant_id <> ''::text)),
    CONSTRAINT distribution_catalog_rule_subject_nonempty CHECK ((subject_id <> ''::text))
);

CREATE UNIQUE INDEX distribution_catalog_rule_uniq
    ON public.distribution_catalog_rule USING btree (tenant_id, tenant_product_id, source_module, subject_kind, subject_id, level_id) NULLS NOT DISTINCT;
CREATE INDEX distribution_catalog_rule_source_idx
    ON public.distribution_catalog_rule USING btree (tenant_id, source_module);

CREATE TABLE public.distribution_commission (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    source_module text NOT NULL,
    source_id text NOT NULL,
    buyer_id text NOT NULL,
    receiver_id text NOT NULL,
    kind text DEFAULT 'order'::text NOT NULL,
    tier integer NOT NULL,
    level_id text,
    commission_mode text,
    region_level text,
    quantity bigint DEFAULT 1 NOT NULL,
    base_cents bigint NOT NULL,
    bps integer NOT NULL,
    amount_cents bigint NOT NULL,
    reversed_cents bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'frozen'::text NOT NULL,
    product_id text,
    sku_id text,
    available_at_unix_ms bigint DEFAULT 0 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_commission_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_commission_kind_check CHECK ((kind = ANY (ARRAY['order'::text, 'self'::text, 'invite'::text, 'region'::text]))),
    CONSTRAINT distribution_commission_tier_check CHECK ((tier >= 0 AND tier <= 2)),
    CONSTRAINT distribution_commission_mode_check CHECK ((commission_mode IS NULL OR commission_mode = ANY (ARRAY['percent'::text, 'fixed'::text]))),
    CONSTRAINT distribution_commission_region_check CHECK ((region_level IS NULL OR region_level = ANY (ARRAY['province'::text, 'city'::text, 'district'::text]))),
    CONSTRAINT distribution_commission_status_check CHECK ((status = ANY (ARRAY['frozen'::text, 'available'::text, 'cancelled'::text]))),
    CONSTRAINT distribution_commission_amount_check CHECK ((amount_cents >= 0 AND reversed_cents >= 0 AND quantity >= 1))
);

CREATE UNIQUE INDEX distribution_commission_source_uniq
    ON public.distribution_commission USING btree (tenant_id, tenant_product_id, source_module, source_id, receiver_id, kind, tier, region_level) NULLS NOT DISTINCT;
CREATE INDEX distribution_commission_receiver_idx
    ON public.distribution_commission USING btree (tenant_id, receiver_id, status, created_at_unix_ms DESC);
CREATE INDEX distribution_commission_release_idx
    ON public.distribution_commission USING btree (status, available_at_unix_ms);

CREATE TABLE public.distribution_ledger (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    kind text NOT NULL,
    amount_cents bigint NOT NULL,
    commission_id text,
    withdrawal_id text,
    note text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_ledger_pkey PRIMARY KEY (id)
);

CREATE INDEX distribution_ledger_member_idx
    ON public.distribution_ledger USING btree (tenant_id, member_id, created_at_unix_ms DESC);

CREATE TABLE public.distribution_withdrawal (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    amount_cents bigint NOT NULL,
    fee_cents bigint DEFAULT 0 NOT NULL,
    net_cents bigint NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    channel text NOT NULL,
    account_name text NOT NULL,
    account_no text NOT NULL,
    operator text,
    note text,
    external_ref text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    decided_at_unix_ms bigint,
    CONSTRAINT distribution_withdrawal_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_withdrawal_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'approved'::text, 'rejected'::text, 'paid'::text]))),
    CONSTRAINT distribution_withdrawal_amount_check CHECK ((amount_cents > 0))
);

CREATE INDEX distribution_withdrawal_member_idx
    ON public.distribution_withdrawal USING btree (tenant_id, member_id, created_at_unix_ms DESC);
CREATE INDEX distribution_withdrawal_status_idx
    ON public.distribution_withdrawal USING btree (tenant_id, status, created_at_unix_ms DESC);

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX distribution_rule_tenant_product_idx ON public.distribution_rule USING btree (tenant_product_id);
CREATE INDEX distribution_level_tenant_product_idx ON public.distribution_level USING btree (tenant_product_id);
CREATE INDEX distribution_region_agent_tenant_product_idx ON public.distribution_region_agent USING btree (tenant_product_id);
CREATE INDEX distribution_member_tenant_product_idx ON public.distribution_member USING btree (tenant_product_id);
CREATE INDEX distribution_account_tenant_product_idx ON public.distribution_account USING btree (tenant_product_id);
CREATE INDEX distribution_catalog_rule_tenant_product_idx ON public.distribution_catalog_rule USING btree (tenant_product_id);
CREATE INDEX distribution_commission_tenant_product_idx ON public.distribution_commission USING btree (tenant_product_id);
CREATE INDEX distribution_ledger_tenant_product_idx ON public.distribution_ledger USING btree (tenant_product_id);
CREATE INDEX distribution_withdrawal_tenant_product_idx ON public.distribution_withdrawal USING btree (tenant_product_id);
