CREATE TABLE public.affiliate_settlement (
    id text NOT NULL,
    order_id text NOT NULL,
    total_cents bigint NOT NULL,
    commission_bps integer NOT NULL,
    rule_code text NOT NULL,
    created_at timestamp with time zone DEFAULT now() NOT NULL
);

ALTER TABLE ONLY public.affiliate_settlement
    ADD CONSTRAINT affiliate_settlement_pkey PRIMARY KEY (id);
