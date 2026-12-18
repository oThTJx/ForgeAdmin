-- Commerce baseline: merchants, catalog, inventory, orders, refunds, settlements.
-- Single-merchant deployments use the seeded `default` merchant; multi-merchant
-- deployments manage merchants explicitly.

CREATE TABLE public.mall_merchant (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    contact_name text,
    contact_phone text,
    commission_bps integer DEFAULT 0 NOT NULL,
    currency text DEFAULT 'CNY'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_merchant_status_check CHECK ((status = ANY (ARRAY['active'::text, 'suspended'::text, 'closed'::text]))),
    CONSTRAINT mall_merchant_commission_check CHECK ((commission_bps >= 0 AND commission_bps <= 10000)),
    CONSTRAINT mall_merchant_currency_check CHECK ((length(currency) = 3))
);

CREATE TABLE public.mall_group_activity (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    sku_id text NOT NULL,
    group_price_cents bigint NOT NULL,
    required_members integer NOT NULL,
    limit_per_member integer DEFAULT 1 NOT NULL,
    duration_hours bigint DEFAULT 24 NOT NULL,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_group_activity_pkey PRIMARY KEY (id),
    CONSTRAINT mall_group_activity_check CHECK ((group_price_cents >= 0 AND required_members >= 2 AND limit_per_member > 0 AND duration_hours > 0)),
    CONSTRAINT mall_group_activity_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.mall_group_record (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    activity_id text NOT NULL,
    leader_member_id text NOT NULL,
    user_count integer DEFAULT 1 NOT NULL,
    required_members integer NOT NULL,
    status text DEFAULT 'in_progress'::text NOT NULL,
    expire_at_unix_ms bigint NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_group_record_pkey PRIMARY KEY (id),
    CONSTRAINT mall_group_record_status_check CHECK ((status = ANY (ARRAY['in_progress'::text, 'success'::text, 'failed'::text])))
);

CREATE TABLE public.mall_group_member (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    record_id text NOT NULL,
    member_id text NOT NULL,
    order_id text,
    joined_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_group_member_pkey PRIMARY KEY (record_id, member_id)
);

CREATE TABLE public.mall_bargain_activity (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    sku_id text NOT NULL,
    first_price_cents bigint NOT NULL,
    floor_price_cents bigint NOT NULL,
    min_reduce_cents bigint NOT NULL,
    max_reduce_cents bigint NOT NULL,
    help_max_count integer NOT NULL,
    duration_hours bigint DEFAULT 24 NOT NULL,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_bargain_activity_pkey PRIMARY KEY (id),
    CONSTRAINT mall_bargain_activity_check CHECK ((first_price_cents >= floor_price_cents AND floor_price_cents >= 0 AND min_reduce_cents > 0 AND max_reduce_cents >= min_reduce_cents AND help_max_count > 0 AND duration_hours > 0)),
    CONSTRAINT mall_bargain_activity_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.mall_bargain_record (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    activity_id text NOT NULL,
    member_id text NOT NULL,
    current_price_cents bigint NOT NULL,
    help_count integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'in_progress'::text NOT NULL,
    expire_at_unix_ms bigint NOT NULL,
    order_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_bargain_record_pkey PRIMARY KEY (id),
    CONSTRAINT mall_bargain_record_status_check CHECK ((status = ANY (ARRAY['in_progress'::text, 'success'::text, 'failed'::text, 'ordered'::text])))
);

CREATE TABLE public.mall_bargain_help (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    record_id text NOT NULL,
    helper_member_id text NOT NULL,
    reduce_cents bigint NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_bargain_help_pkey PRIMARY KEY (id),
    CONSTRAINT mall_bargain_help_record_helper_key UNIQUE (record_id, helper_member_id)
);

CREATE TABLE public.mall_points_activity (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    sku_id text NOT NULL,
    points_cost bigint NOT NULL,
    stock integer DEFAULT 0 NOT NULL,
    total_stock integer DEFAULT 0 NOT NULL,
    per_member_limit integer DEFAULT 1 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_points_activity_pkey PRIMARY KEY (id),
    CONSTRAINT mall_points_activity_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_points_activity_check CHECK ((points_cost > 0 AND stock >= 0 AND total_stock >= 0 AND per_member_limit > 0 AND stock <= total_stock))
);

CREATE TABLE public.mall_points_redeem (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    activity_id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    order_id text NOT NULL,
    points bigint NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_points_redeem_pkey PRIMARY KEY (id),
    CONSTRAINT mall_points_redeem_order_key UNIQUE (order_id)
);

CREATE INDEX mall_points_redeem_member_idx
    ON public.mall_points_redeem USING btree (tenant_id, member_id, activity_id, created_at_unix_ms DESC);
CREATE TABLE public.mall_flash_sale (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_flash_sale_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.mall_flash_item (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    sale_id text NOT NULL,
    sku_id text NOT NULL,
    price_cents bigint NOT NULL,
    quota integer NOT NULL,
    sold integer DEFAULT 0 NOT NULL,
    limit_per_member integer DEFAULT 1 NOT NULL,
    CONSTRAINT mall_flash_item_pkey PRIMARY KEY (id),
    CONSTRAINT mall_flash_item_amount_check CHECK ((price_cents >= 0 AND quota >= 0 AND sold >= 0 AND limit_per_member > 0))
);

CREATE UNIQUE INDEX mall_flash_item_sale_sku_uniq
    ON public.mall_flash_item USING btree (sale_id, sku_id);

CREATE TABLE public.mall_full_reduction (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    threshold_cents bigint NOT NULL,
    discount_cents bigint NOT NULL,
    currency text DEFAULT 'CNY'::text NOT NULL,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_full_reduction_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_full_reduction_amount_check CHECK ((threshold_cents > 0 AND discount_cents > 0))
);

CREATE TABLE public.mall_member_level (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    min_growth bigint DEFAULT 0 NOT NULL,
    discount_bps integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_member_level_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_member_level_discount_check CHECK ((discount_bps >= 0 AND discount_bps <= 10000))
);

CREATE TABLE public.mall_member_account (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    level_id text,
    growth bigint DEFAULT 0 NOT NULL,
    points bigint DEFAULT 0 NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_member_account_pkey PRIMARY KEY (tenant_id, tenant_product_id, member_id),
    CONSTRAINT mall_member_account_points_check CHECK ((points >= 0))
);

CREATE TABLE public.mall_member_ledger (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    kind text NOT NULL,
    growth_delta bigint DEFAULT 0 NOT NULL,
    points_delta bigint DEFAULT 0 NOT NULL,
    order_id text,
    note text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_signin_log (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    day text NOT NULL,
    points bigint DEFAULT 0 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_brand (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    logo_url text,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_brand_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.mall_freight_template (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    name text NOT NULL,
    base_cents bigint DEFAULT 0 NOT NULL,
    free_over_cents bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_freight_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_freight_amount_check CHECK ((base_cents >= 0 AND free_over_cents >= 0))
);

CREATE TABLE public.mall_category (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    parent_id text,
    name text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_category_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text])))
);

CREATE TABLE public.mall_product (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    merchant_id text NOT NULL,
    category_id text,
    brand_id text,
    freight_template_id text,
    title text NOT NULL,
    subtitle text,
    description text,
    images jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'draft'::text NOT NULL,
    sort integer DEFAULT 0 NOT NULL,
    sales bigint DEFAULT 0 NOT NULL,
    tax_bps integer DEFAULT 0 NOT NULL,
    tenant_id text,
    deleted boolean DEFAULT false NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_product_status_check CHECK ((status = ANY (ARRAY['draft'::text, 'on_sale'::text, 'off_sale'::text, 'archived'::text]))),
    CONSTRAINT mall_product_tax_check CHECK ((tax_bps >= 0 AND tax_bps <= 10000))
);

CREATE TABLE public.mall_sku (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    product_id text NOT NULL,
    merchant_id text NOT NULL,
    code text NOT NULL,
    spec jsonb DEFAULT '{}'::jsonb NOT NULL,
    price_cents bigint DEFAULT 0 NOT NULL,
    compare_at_cents bigint,
    cost_cents bigint,
    stock bigint DEFAULT 0 NOT NULL,
    reserved bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    version bigint DEFAULT 1 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_sku_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_sku_stock_check CHECK ((stock >= 0 AND reserved >= 0)),
    CONSTRAINT mall_sku_price_check CHECK ((price_cents >= 0))
);


CREATE TABLE public.mall_coupon (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    code text NOT NULL,
    name text NOT NULL,
    kind text NOT NULL,
    value bigint NOT NULL,
    min_spend_cents bigint DEFAULT 0 NOT NULL,
    max_discount_cents bigint,
    starts_at_unix_ms bigint DEFAULT 0 NOT NULL,
    ends_at_unix_ms bigint DEFAULT 0 NOT NULL,
    total_quota integer DEFAULT 0 NOT NULL,
    per_member_limit integer DEFAULT 1 NOT NULL,
    used_count integer DEFAULT 0 NOT NULL,
    status text DEFAULT 'active'::text NOT NULL,
    currency text DEFAULT 'CNY'::text NOT NULL,
    tenant_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_coupon_kind_check CHECK ((kind = ANY (ARRAY['fixed'::text, 'percent'::text]))),
    CONSTRAINT mall_coupon_status_check CHECK ((status = ANY (ARRAY['active'::text, 'disabled'::text]))),
    CONSTRAINT mall_coupon_value_check CHECK ((value > 0)),
    CONSTRAINT mall_coupon_quota_check CHECK ((total_quota >= 0 AND per_member_limit > 0))
);

CREATE TABLE public.mall_coupon_claim (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    coupon_id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    status text DEFAULT 'unused'::text NOT NULL,
    order_id text,
    claimed_at_unix_ms bigint DEFAULT 0 NOT NULL,
    used_at_unix_ms bigint,
    CONSTRAINT mall_coupon_claim_status_check CHECK ((status = ANY (ARRAY['unused'::text, 'used'::text, 'expired'::text])))
);

CREATE TABLE public.mall_cart_item (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    tenant_id text NOT NULL,
    buyer_id text NOT NULL,
    sku_id text NOT NULL,
    quantity integer DEFAULT 1 NOT NULL,
    selected boolean DEFAULT true NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_cart_quantity_check CHECK ((quantity > 0))
);

CREATE TABLE public.mall_shipment_event (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    shipment_id text NOT NULL,
    status text NOT NULL,
    description text,
    occurred_at_unix_ms bigint DEFAULT 0 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_return_request (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    order_item_id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    quantity integer NOT NULL,
    reason text NOT NULL,
    status text DEFAULT 'requested'::text NOT NULL,
    inspection_note text,
    refund_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_return_quantity_check CHECK ((quantity > 0)),
    CONSTRAINT mall_return_status_check CHECK ((status = ANY (ARRAY['requested'::text, 'approved'::text, 'rejected'::text, 'received'::text, 'inspected'::text])))
);

CREATE TABLE public.mall_review (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    product_id text NOT NULL,
    order_item_id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    rating integer NOT NULL,
    content text NOT NULL,
    images jsonb DEFAULT '[]'::jsonb NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    reply text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_review_rating_check CHECK ((rating >= 1 AND rating <= 5)),
    CONSTRAINT mall_review_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'approved'::text, 'rejected'::text]))),
    CONSTRAINT mall_review_order_item_key UNIQUE (order_item_id)
);

CREATE TABLE public.mall_invoice_request (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    tenant_id text NOT NULL,
    member_id text NOT NULL,
    kind text DEFAULT 'personal'::text NOT NULL,
    title text NOT NULL,
    tax_no text,
    email text,
    status text DEFAULT 'requested'::text NOT NULL,
    invoice_url text,
    note text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    updated_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_invoice_kind_check CHECK ((kind = ANY (ARRAY['personal'::text, 'company'::text]))),
    CONSTRAINT mall_invoice_status_check CHECK ((status = ANY (ARRAY['requested'::text, 'issued'::text, 'rejected'::text]))),
    CONSTRAINT mall_invoice_order_key UNIQUE (order_id)
);

CREATE TABLE public.mall_inventory_ledger (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    sku_id text NOT NULL,
    order_id text,
    delta_stock bigint NOT NULL,
    delta_reserved bigint NOT NULL,
    reason text NOT NULL,
    actor text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_order (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_no text NOT NULL,
    checkout_no text NOT NULL,
    merchant_id text NOT NULL,
    buyer_id text NOT NULL,
    status text DEFAULT 'pending_payment'::text NOT NULL,
    payment_status text DEFAULT 'unpaid'::text NOT NULL,
    fulfillment_status text DEFAULT 'unfulfilled'::text NOT NULL,
    total_cents bigint DEFAULT 0 NOT NULL,
    discount_cents bigint DEFAULT 0 NOT NULL,
    member_discount_cents bigint DEFAULT 0 NOT NULL,
    points_discount_cents bigint DEFAULT 0 NOT NULL,
    shipping_cents bigint DEFAULT 0 NOT NULL,
    tax_cents bigint DEFAULT 0 NOT NULL,
    currency text DEFAULT 'CNY'::text NOT NULL,
    payable_cents bigint DEFAULT 0 NOT NULL,
    paid_cents bigint DEFAULT 0 NOT NULL,
    refunded_cents bigint DEFAULT 0 NOT NULL,
    address jsonb DEFAULT '{}'::jsonb NOT NULL,
    remark text,
    tenant_id text,
    version bigint DEFAULT 1 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    paid_at_unix_ms bigint,
    shipped_at_unix_ms bigint,
    completed_at_unix_ms bigint,
    cancelled_at_unix_ms bigint,
    CONSTRAINT mall_order_status_check CHECK ((status = ANY (ARRAY['pending_payment'::text, 'paid'::text, 'shipped'::text, 'completed'::text, 'cancelled'::text]))),
    CONSTRAINT mall_order_payment_status_check CHECK ((payment_status = ANY (ARRAY['unpaid'::text, 'paid'::text, 'partially_refunded'::text, 'refunded'::text]))),
    CONSTRAINT mall_order_fulfillment_status_check CHECK ((fulfillment_status = ANY (ARRAY['unfulfilled'::text, 'shipped'::text, 'delivered'::text])))
);

CREATE TABLE public.mall_order_item (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    product_id text NOT NULL,
    sku_id text NOT NULL,
    product_title text NOT NULL,
    sku_code text NOT NULL,
    spec jsonb DEFAULT '{}'::jsonb NOT NULL,
    unit_price_cents bigint NOT NULL,
    quantity integer NOT NULL,
    total_cents bigint NOT NULL,
    tax_cents bigint DEFAULT 0 NOT NULL,
    flash_sale_id text,
    refunded_quantity integer DEFAULT 0 NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_order_item_quantity_check CHECK ((quantity > 0)),
    CONSTRAINT mall_order_item_refunded_check CHECK ((refunded_quantity >= 0 AND refunded_quantity <= quantity))
);

CREATE TABLE public.mall_order_event (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    event text NOT NULL,
    from_status text,
    to_status text,
    actor text,
    note text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_order_payment (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    provider text NOT NULL,
    channel text,
    amount_cents bigint NOT NULL,
    status text DEFAULT 'paid'::text NOT NULL,
    external_no text,
    gateway_attempt_id text,
    paid_at_unix_ms bigint NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    CONSTRAINT mall_order_payment_status_check CHECK ((status = ANY (ARRAY['paid'::text, 'refunded'::text, 'partially_refunded'::text])))
);

CREATE TABLE public.mall_shipment (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    carrier text NOT NULL,
    tracking_no text NOT NULL,
    status text DEFAULT 'shipped'::text NOT NULL,
    shipped_at_unix_ms bigint NOT NULL,
    delivered_at_unix_ms bigint,
    CONSTRAINT mall_shipment_status_check CHECK ((status = ANY (ARRAY['shipped'::text, 'delivered'::text])))
);

CREATE TABLE public.mall_refund (
    tenant_id text DEFAULT NULLIF(current_setting('app.tenant_id', true), '') NOT NULL,
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    order_id text NOT NULL,
    order_item_id text,
    amount_cents bigint NOT NULL,
    currency text DEFAULT 'CNY'::text NOT NULL,
    quantity integer,
    reason text NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    operator text,
    note text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    decided_at_unix_ms bigint,
    CONSTRAINT mall_refund_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'completed'::text, 'rejected'::text]))),
    CONSTRAINT mall_refund_amount_check CHECK ((amount_cents >= 0))
);

CREATE TABLE public.mall_merchant_ledger (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    merchant_id text NOT NULL,
    tenant_id text,
    order_id text,
    kind text NOT NULL,
    amount_cents bigint NOT NULL,
    settled boolean DEFAULT false NOT NULL,
    settlement_id text,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL
);

CREATE TABLE public.mall_settlement (
    tenant_product_id text DEFAULT NULLIF(current_setting('app.tenant_product_id', true), '') NOT NULL,
    id text NOT NULL,
    merchant_id text NOT NULL,
    tenant_id text,
    period_start text NOT NULL,
    period_end text NOT NULL,
    gross_cents bigint DEFAULT 0 NOT NULL,
    commission_cents bigint DEFAULT 0 NOT NULL,
    refund_cents bigint DEFAULT 0 NOT NULL,
    net_cents bigint DEFAULT 0 NOT NULL,
    status text DEFAULT 'pending'::text NOT NULL,
    created_at_unix_ms bigint DEFAULT 0 NOT NULL,
    paid_at_unix_ms bigint,
    CONSTRAINT mall_settlement_status_check CHECK ((status = ANY (ARRAY['pending'::text, 'paid'::text])))
);

ALTER TABLE ONLY public.mall_merchant
    ADD CONSTRAINT mall_merchant_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_category
    ADD CONSTRAINT mall_category_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_brand
    ADD CONSTRAINT mall_brand_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_member_level
    ADD CONSTRAINT mall_member_level_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_full_reduction
    ADD CONSTRAINT mall_full_reduction_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_flash_sale
    ADD CONSTRAINT mall_flash_sale_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_member_ledger
    ADD CONSTRAINT mall_member_ledger_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_signin_log
    ADD CONSTRAINT mall_signin_log_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_freight_template
    ADD CONSTRAINT mall_freight_template_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_product
    ADD CONSTRAINT mall_product_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_sku
    ADD CONSTRAINT mall_sku_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_sku
    ADD CONSTRAINT mall_sku_product_code_key UNIQUE (product_id, code);

ALTER TABLE ONLY public.mall_inventory_ledger
    ADD CONSTRAINT mall_inventory_ledger_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_order
    ADD CONSTRAINT mall_order_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_order
    ADD CONSTRAINT mall_order_no_key UNIQUE (order_no);

ALTER TABLE ONLY public.mall_order_item
    ADD CONSTRAINT mall_order_item_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_order_item
    ADD CONSTRAINT mall_order_item_order_sku_key UNIQUE (order_id, sku_id);

ALTER TABLE ONLY public.mall_order_event
    ADD CONSTRAINT mall_order_event_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_order_payment
    ADD CONSTRAINT mall_order_payment_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_shipment
    ADD CONSTRAINT mall_shipment_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_refund
    ADD CONSTRAINT mall_refund_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_merchant_ledger
    ADD CONSTRAINT mall_merchant_ledger_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_settlement
    ADD CONSTRAINT mall_settlement_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_coupon
    ADD CONSTRAINT mall_coupon_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_review
    ADD CONSTRAINT mall_review_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_return_request
    ADD CONSTRAINT mall_return_request_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_shipment_event
    ADD CONSTRAINT mall_shipment_event_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_invoice_request
    ADD CONSTRAINT mall_invoice_request_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_coupon_claim
    ADD CONSTRAINT mall_coupon_claim_pkey PRIMARY KEY (id);

ALTER TABLE ONLY public.mall_product
    ADD CONSTRAINT mall_product_merchant_id_fkey FOREIGN KEY (merchant_id) REFERENCES public.mall_merchant(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mall_sku
    ADD CONSTRAINT mall_sku_product_id_fkey FOREIGN KEY (product_id) REFERENCES public.mall_product(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_order
    ADD CONSTRAINT mall_order_merchant_id_fkey FOREIGN KEY (merchant_id) REFERENCES public.mall_merchant(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mall_order_item
    ADD CONSTRAINT mall_order_item_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_order_event
    ADD CONSTRAINT mall_order_event_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_order_payment
    ADD CONSTRAINT mall_order_payment_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_shipment
    ADD CONSTRAINT mall_shipment_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_refund
    ADD CONSTRAINT mall_refund_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_merchant_ledger
    ADD CONSTRAINT mall_merchant_ledger_merchant_id_fkey FOREIGN KEY (merchant_id) REFERENCES public.mall_merchant(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mall_return_request
    ADD CONSTRAINT mall_return_request_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_return_request
    ADD CONSTRAINT mall_return_request_order_item_id_fkey FOREIGN KEY (order_item_id) REFERENCES public.mall_order_item(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_flash_item
    ADD CONSTRAINT mall_flash_item_sale_id_fkey FOREIGN KEY (sale_id) REFERENCES public.mall_flash_sale(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_shipment_event
    ADD CONSTRAINT mall_shipment_event_shipment_id_fkey FOREIGN KEY (shipment_id) REFERENCES public.mall_shipment(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_review
    ADD CONSTRAINT mall_review_product_id_fkey FOREIGN KEY (product_id) REFERENCES public.mall_product(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_review
    ADD CONSTRAINT mall_review_order_item_id_fkey FOREIGN KEY (order_item_id) REFERENCES public.mall_order_item(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_invoice_request
    ADD CONSTRAINT mall_invoice_order_id_fkey FOREIGN KEY (order_id) REFERENCES public.mall_order(id) ON DELETE CASCADE;

ALTER TABLE ONLY public.mall_coupon_claim
    ADD CONSTRAINT mall_coupon_claim_coupon_id_fkey FOREIGN KEY (coupon_id) REFERENCES public.mall_coupon(id) ON DELETE RESTRICT;

ALTER TABLE ONLY public.mall_settlement
    ADD CONSTRAINT mall_settlement_merchant_id_fkey FOREIGN KEY (merchant_id) REFERENCES public.mall_merchant(id) ON DELETE RESTRICT;

CREATE INDEX mall_product_merchant_idx ON public.mall_product USING btree (merchant_id);
CREATE INDEX mall_product_category_idx ON public.mall_product USING btree (category_id);
CREATE INDEX mall_product_status_idx ON public.mall_product USING btree (status);
CREATE INDEX mall_product_tenant_idx ON public.mall_product USING btree (tenant_id);
CREATE INDEX mall_shipment_event_shipment_idx ON public.mall_shipment_event USING btree (shipment_id, occurred_at_unix_ms DESC);
CREATE INDEX mall_return_status_idx ON public.mall_return_request USING btree (tenant_id, status, created_at_unix_ms DESC);
CREATE INDEX mall_return_order_idx ON public.mall_return_request USING btree (order_id);
CREATE INDEX mall_review_product_idx ON public.mall_review USING btree (product_id, status, created_at_unix_ms DESC);
CREATE INDEX mall_review_tenant_idx ON public.mall_review USING btree (tenant_id, member_id);
CREATE INDEX mall_invoice_status_idx ON public.mall_invoice_request USING btree (status, created_at_unix_ms DESC);
CREATE INDEX mall_invoice_member_idx ON public.mall_invoice_request USING btree (tenant_id, member_id);
CREATE INDEX mall_group_record_activity_idx ON public.mall_group_record USING btree (activity_id, status, created_at_unix_ms DESC);
CREATE INDEX mall_group_member_member_idx ON public.mall_group_member USING btree (member_id);
CREATE INDEX mall_bargain_record_member_idx ON public.mall_bargain_record USING btree (member_id, status, created_at_unix_ms DESC);
CREATE INDEX mall_bargain_help_record_idx ON public.mall_bargain_help USING btree (record_id);
CREATE INDEX mall_points_activity_status_idx ON public.mall_points_activity USING btree (status, created_at_unix_ms DESC);
CREATE INDEX mall_flash_sale_window_idx ON public.mall_flash_sale USING btree (status, starts_at_unix_ms, ends_at_unix_ms);
CREATE INDEX mall_flash_item_sku_idx ON public.mall_flash_item USING btree (sku_id);
CREATE UNIQUE INDEX mall_full_reduction_tenant_name_uniq ON public.mall_full_reduction USING btree (COALESCE(tenant_id, ''::text), tenant_product_id, name);
CREATE INDEX mall_full_reduction_window_idx ON public.mall_full_reduction USING btree (status, starts_at_unix_ms, ends_at_unix_ms);
CREATE UNIQUE INDEX mall_member_level_tenant_name_uniq ON public.mall_member_level USING btree (COALESCE(tenant_id, ''::text), tenant_product_id, name);
CREATE UNIQUE INDEX mall_member_ledger_ref_uniq ON public.mall_member_ledger USING btree (tenant_id, tenant_product_id, member_id, kind, order_id) WHERE order_id IS NOT NULL;
CREATE UNIQUE INDEX mall_signin_member_day_uniq ON public.mall_signin_log USING btree (tenant_id, tenant_product_id, member_id, day);
CREATE INDEX mall_member_account_tenant_idx ON public.mall_member_account USING btree (tenant_id, updated_at_unix_ms DESC);
CREATE UNIQUE INDEX mall_brand_tenant_name_uniq ON public.mall_brand USING btree (COALESCE(tenant_id, ''::text), tenant_product_id, name);
CREATE UNIQUE INDEX mall_freight_tenant_name_uniq ON public.mall_freight_template USING btree (COALESCE(tenant_id, ''::text), tenant_product_id, name);
CREATE INDEX mall_brand_status_idx ON public.mall_brand USING btree (status, sort);
CREATE INDEX mall_freight_status_idx ON public.mall_freight_template USING btree (status);
CREATE UNIQUE INDEX mall_coupon_tenant_code_uniq ON public.mall_coupon USING btree (COALESCE(tenant_id, ''::text), tenant_product_id, code);
CREATE INDEX mall_coupon_status_idx ON public.mall_coupon USING btree (status, ends_at_unix_ms);
CREATE INDEX mall_coupon_claim_member_idx ON public.mall_coupon_claim USING btree (tenant_id, member_id, status);
CREATE INDEX mall_coupon_claim_coupon_idx ON public.mall_coupon_claim USING btree (coupon_id);
CREATE UNIQUE INDEX mall_cart_item_uniq ON public.mall_cart_item USING btree (tenant_id, tenant_product_id, buyer_id, sku_id);
CREATE INDEX mall_cart_item_buyer_idx ON public.mall_cart_item USING btree (tenant_id, buyer_id, selected);
CREATE INDEX mall_sku_product_idx ON public.mall_sku USING btree (product_id);
CREATE INDEX mall_sku_merchant_idx ON public.mall_sku USING btree (merchant_id);
CREATE INDEX mall_order_merchant_idx ON public.mall_order USING btree (merchant_id);
CREATE INDEX mall_order_buyer_idx ON public.mall_order USING btree (buyer_id);
CREATE UNIQUE INDEX mall_settlement_window_uniq
    ON public.mall_settlement USING btree
    (merchant_id, COALESCE(tenant_id, ''::text), tenant_product_id, period_start, period_end);
CREATE UNIQUE INDEX mall_order_checkout_uniq
    ON public.mall_order USING btree (buyer_id, checkout_no, merchant_id, tenant_id, tenant_product_id);
CREATE INDEX mall_order_checkout_idx ON public.mall_order USING btree (checkout_no);
CREATE INDEX mall_order_status_idx ON public.mall_order USING btree (status);
CREATE INDEX mall_order_tenant_idx ON public.mall_order USING btree (tenant_id);
CREATE INDEX mall_order_created_idx ON public.mall_order USING btree (created_at_unix_ms DESC);
CREATE INDEX mall_refund_order_idx ON public.mall_refund USING btree (order_id);
CREATE INDEX mall_refund_status_idx ON public.mall_refund USING btree (status);
CREATE INDEX mall_ledger_merchant_idx ON public.mall_merchant_ledger USING btree (merchant_id, tenant_id, settled, created_at_unix_ms);
CREATE INDEX mall_settlement_merchant_idx ON public.mall_settlement USING btree (merchant_id, tenant_id, created_at_unix_ms DESC);

-- TenantProduct instance scope indexes (2026-12-18)
CREATE INDEX mall_merchant_tenant_product_idx ON public.mall_merchant USING btree (tenant_product_id);
CREATE INDEX mall_group_activity_tenant_product_idx ON public.mall_group_activity USING btree (tenant_product_id);
CREATE INDEX mall_group_record_tenant_product_idx ON public.mall_group_record USING btree (tenant_product_id);
CREATE INDEX mall_group_member_tenant_product_idx ON public.mall_group_member USING btree (tenant_product_id);
CREATE INDEX mall_bargain_activity_tenant_product_idx ON public.mall_bargain_activity USING btree (tenant_product_id);
CREATE INDEX mall_bargain_record_tenant_product_idx ON public.mall_bargain_record USING btree (tenant_product_id);
CREATE INDEX mall_bargain_help_tenant_product_idx ON public.mall_bargain_help USING btree (tenant_product_id);
CREATE INDEX mall_points_activity_tenant_product_idx ON public.mall_points_activity USING btree (tenant_product_id);
CREATE INDEX mall_points_redeem_tenant_product_idx ON public.mall_points_redeem USING btree (tenant_product_id);
CREATE INDEX mall_flash_sale_tenant_product_idx ON public.mall_flash_sale USING btree (tenant_product_id);
CREATE INDEX mall_flash_item_tenant_product_idx ON public.mall_flash_item USING btree (tenant_product_id);
CREATE INDEX mall_full_reduction_tenant_product_idx ON public.mall_full_reduction USING btree (tenant_product_id);
CREATE INDEX mall_member_level_tenant_product_idx ON public.mall_member_level USING btree (tenant_product_id);
CREATE INDEX mall_member_account_tenant_product_idx ON public.mall_member_account USING btree (tenant_product_id);
CREATE INDEX mall_member_ledger_tenant_product_idx ON public.mall_member_ledger USING btree (tenant_product_id);
CREATE INDEX mall_signin_log_tenant_product_idx ON public.mall_signin_log USING btree (tenant_product_id);
CREATE INDEX mall_brand_tenant_product_idx ON public.mall_brand USING btree (tenant_product_id);
CREATE INDEX mall_freight_template_tenant_product_idx ON public.mall_freight_template USING btree (tenant_product_id);
CREATE INDEX mall_category_tenant_product_idx ON public.mall_category USING btree (tenant_product_id);
CREATE INDEX mall_product_tenant_product_idx ON public.mall_product USING btree (tenant_product_id);
CREATE INDEX mall_sku_tenant_product_idx ON public.mall_sku USING btree (tenant_product_id);
CREATE INDEX mall_coupon_tenant_product_idx ON public.mall_coupon USING btree (tenant_product_id);
CREATE INDEX mall_coupon_claim_tenant_product_idx ON public.mall_coupon_claim USING btree (tenant_product_id);
CREATE INDEX mall_cart_item_tenant_product_idx ON public.mall_cart_item USING btree (tenant_product_id);
CREATE INDEX mall_shipment_event_tenant_product_idx ON public.mall_shipment_event USING btree (tenant_product_id);
CREATE INDEX mall_return_request_tenant_product_idx ON public.mall_return_request USING btree (tenant_product_id);
CREATE INDEX mall_review_tenant_product_idx ON public.mall_review USING btree (tenant_product_id);
CREATE INDEX mall_invoice_request_tenant_product_idx ON public.mall_invoice_request USING btree (tenant_product_id);
CREATE INDEX mall_inventory_ledger_tenant_product_idx ON public.mall_inventory_ledger USING btree (tenant_product_id);
CREATE INDEX mall_order_tenant_product_idx ON public.mall_order USING btree (tenant_product_id);
CREATE INDEX mall_order_item_tenant_product_idx ON public.mall_order_item USING btree (tenant_product_id);
CREATE INDEX mall_order_event_tenant_product_idx ON public.mall_order_event USING btree (tenant_product_id);
CREATE INDEX mall_order_payment_tenant_product_idx ON public.mall_order_payment USING btree (tenant_product_id);
CREATE INDEX mall_shipment_tenant_product_idx ON public.mall_shipment USING btree (tenant_product_id);
CREATE INDEX mall_refund_tenant_product_idx ON public.mall_refund USING btree (tenant_product_id);
CREATE INDEX mall_merchant_ledger_tenant_product_idx ON public.mall_merchant_ledger USING btree (tenant_product_id);
CREATE INDEX mall_settlement_tenant_product_idx ON public.mall_settlement USING btree (tenant_product_id);
