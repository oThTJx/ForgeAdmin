CREATE TABLE public.affiliate_settlement (
    id text NOT NULL,
    order_id text NOT NULL,
    total_cents bigint NOT NULL,
    commission_bps integer NOT NULL,
    rule_code text NOT NULL,
    tenant_id text,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.affiliate_settlement
    ADD CONSTRAINT affiliate_settlement_pkey PRIMARY KEY (id);

CREATE INDEX affiliate_settlement_tenant_idx
    ON public.affiliate_settlement USING btree (tenant_id);
