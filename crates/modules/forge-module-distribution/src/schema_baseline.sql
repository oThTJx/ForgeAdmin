CREATE TABLE public.distribution_accrual (
    id text NOT NULL,
    idempotency_key text NOT NULL,
    order_id text NOT NULL,
    total_cents bigint NOT NULL,
    commission_bps integer NOT NULL,
    buyer_id text,
    tenant_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.distribution_accrual
    ADD CONSTRAINT distribution_accrual_idempotency_key_key UNIQUE (idempotency_key);

ALTER TABLE ONLY public.distribution_accrual
    ADD CONSTRAINT distribution_accrual_pkey PRIMARY KEY (id);

CREATE INDEX distribution_accrual_tenant_idx
    ON public.distribution_accrual USING btree (tenant_id);

CREATE TABLE public.distribution_rule (
    id text NOT NULL,
    tenant_id text,
    enabled boolean DEFAULT false NOT NULL,
    first_bps integer DEFAULT 1000 NOT NULL,
    second_bps integer DEFAULT 500 NOT NULL,
    max_depth integer DEFAULT 3 NOT NULL,
    frozen_days bigint DEFAULT 7 NOT NULL,
    min_withdraw_cents bigint DEFAULT 1000 NOT NULL,
    withdraw_fee_bps integer DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_rule_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_rule_bps_check CHECK ((first_bps >= 0 AND first_bps <= 10000 AND second_bps >= 0 AND second_bps <= 10000)),
    CONSTRAINT distribution_rule_depth_check CHECK ((max_depth >= 1 AND max_depth <= 3))
);

CREATE UNIQUE INDEX distribution_rule_tenant_uniq
    ON public.distribution_rule USING btree (COALESCE(tenant_id, ''::text));

CREATE TABLE public.distribution_member (
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    invite_code text NOT NULL,
    inviter_id text,
    depth integer DEFAULT 1 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    joined_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_member_pkey PRIMARY KEY (tenant_id, member_id),
    CONSTRAINT distribution_member_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT distribution_member_depth_check CHECK ((depth >= 1 AND depth <= 3))
);

CREATE UNIQUE INDEX distribution_member_invite_uniq
    ON public.distribution_member USING btree (tenant_id, invite_code);
CREATE INDEX distribution_member_inviter_idx
    ON public.distribution_member USING btree (tenant_id, inviter_id);

CREATE TABLE public.distribution_account (
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    frozen_cents bigint DEFAULT 0 NOT NULL,
    available_cents bigint DEFAULT 0 NOT NULL,
    withdrawn_cents bigint DEFAULT 0 NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_account_pkey PRIMARY KEY (tenant_id, member_id)
);

CREATE TABLE public.distribution_commission (
    id text NOT NULL,
    tenant_id text NOT NULL,
    source_module text NOT NULL,
    source_id text NOT NULL,
    buyer_id text NOT NULL,
    receiver_id text NOT NULL,
    tier integer NOT NULL,
    base_cents bigint NOT NULL,
    bps integer NOT NULL,
    amount_cents bigint NOT NULL,
    reversed_cents bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'frozen'::text NOT NULL,
    available_at_unix_ms bigint DEFAULT 0 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT distribution_commission_pkey PRIMARY KEY (id),
    CONSTRAINT distribution_commission_tier_check CHECK ((tier >= 1 AND tier <= 2)),
    CONSTRAINT distribution_commission_status_check CHECK ((status = ANY (ARRAY['frozen'::text, 'available'::text, 'cancelled'::text]))),
    CONSTRAINT distribution_commission_amount_check CHECK ((amount_cents >= 0 AND reversed_cents >= 0))
);

CREATE UNIQUE INDEX distribution_commission_source_uniq
    ON public.distribution_commission USING btree (tenant_id, source_module, source_id, receiver_id, tier);
CREATE INDEX distribution_commission_receiver_idx
    ON public.distribution_commission USING btree (tenant_id, receiver_id, status, created_at_unix_ms DESC);
CREATE INDEX distribution_commission_release_idx
    ON public.distribution_commission USING btree (status, available_at_unix_ms);

CREATE TABLE public.distribution_ledger (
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
