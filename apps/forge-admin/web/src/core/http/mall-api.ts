import type { ListEnvelope } from "@/core/platform/types";
import type { AdminApiHttpClient } from "@/core/http/admin-api";

export type MallMerchant = {
  id: string;
  name: string;
  status: string;
  contact_name?: string | null;
  contact_phone?: string | null;
  commission_bps: number;
  currency: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallMerchantInput = {
  id?: string;
  name: string;
  status: string;
  contact_name?: string | null;
  contact_phone?: string | null;
  commission_bps: number;
  currency: string;
};

export type MallFlashSaleItem = {
  id: string;
  sale_id: string;
  sku_id: string;
  price_cents: number;
  quota: number;
  sold: number;
  limit_per_member: number;
};

export type MallFlashSale = {
  id: string;
  name: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
  items: MallFlashSaleItem[];
};

export type MallFlashSaleInput = {
  id?: string;
  name: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
  items: Array<{
    id?: string;
    sku_id: string;
    price_cents: number;
    quota: number;
    limit_per_member: number;
  }>;
};

export type MallGroupActivity = {
  id: string;
  name: string;
  sku_id: string;
  group_price_cents: number;
  required_members: number;
  limit_per_member: number;
  duration_hours: number;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallGroupActivityInput = Omit<
  MallGroupActivity,
  "id" | "tenant_id" | "created_at_unix_ms" | "updated_at_unix_ms"
> & { id?: string };

export type MallGroupRecord = {
  id: string;
  activity_id: string;
  leader_member_id: string;
  user_count: number;
  required_members: number;
  status: string;
  expire_at_unix_ms: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallGroupRecordView = {
  record: MallGroupRecord;
  activity: MallGroupActivity;
  members: Array<{
    record_id: string;
    member_id: string;
    order_id?: string | null;
    joined_at_unix_ms: number;
  }>;
};

export type MallBargainActivity = {
  id: string;
  name: string;
  sku_id: string;
  first_price_cents: number;
  floor_price_cents: number;
  min_reduce_cents: number;
  max_reduce_cents: number;
  help_max_count: number;
  duration_hours: number;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallBargainActivityInput = Omit<
  MallBargainActivity,
  "id" | "tenant_id" | "created_at_unix_ms" | "updated_at_unix_ms"
> & { id?: string };

export type MallBargainRecordView = {
  record: {
    id: string;
    activity_id: string;
    member_id: string;
    current_price_cents: number;
    help_count: number;
    status: string;
    expire_at_unix_ms: number;
    order_id?: string | null;
    created_at_unix_ms: number;
    updated_at_unix_ms: number;
  };
  activity: MallBargainActivity;
  helps: Array<{
    record_id: string;
    helper_member_id: string;
    reduce_cents: number;
    created_at_unix_ms: number;
  }>;
};

export type MallPointsActivity = {
  id: string;
  name: string;
  sku_id: string;
  points_cost: number;
  stock: number;
  total_stock: number;
  per_member_limit: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallPointsActivityInput = Omit<
  MallPointsActivity,
  "id" | "tenant_id" | "created_at_unix_ms" | "updated_at_unix_ms"
> & { id?: string };

export type MallFullReduction = {
  id: string;
  name: string;
  threshold_cents: number;
  discount_cents: number;
  currency: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallFullReductionInput = {
  id?: string;
  name: string;
  threshold_cents: number;
  discount_cents: number;
  currency: string;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  status: string;
};

export type MallMemberLevel = {
  id: string;
  name: string;
  min_growth: number;
  discount_bps: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallMemberLevelInput = {
  id?: string;
  name: string;
  min_growth: number;
  discount_bps: number;
  status: string;
};

export type MallMemberAccountView = {
  account: {
    tenant_id: string;
    member_id: string;
    level_id?: string | null;
    growth: number;
    points: number;
    version: number;
    updated_at_unix_ms: number;
  };
  level?: MallMemberLevel | null;
};

export type MallBrand = {
  id: string;
  name: string;
  logo_url?: string | null;
  sort: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallBrandInput = {
  id?: string;
  name: string;
  logo_url?: string | null;
  sort: number;
  status: string;
};

export type MallFreightTemplate = {
  id: string;
  name: string;
  base_cents: number;
  free_over_cents: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallFreightTemplateInput = {
  id?: string;
  name: string;
  base_cents: number;
  free_over_cents: number;
  status: string;
};

export type MallCategory = {
  id: string;
  parent_id?: string | null;
  name: string;
  sort: number;
  status: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallCategoryInput = {
  id?: string;
  parent_id?: string | null;
  name: string;
  sort: number;
  status: string;
};

export type MallSku = {
  id: string;
  product_id: string;
  merchant_id: string;
  code: string;
  spec: unknown;
  price_cents: number;
  compare_at_cents?: number | null;
  cost_cents?: number | null;
  stock: number;
  reserved: number;
  status: string;
  version: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallSkuInput = {
  id?: string;
  code: string;
  spec?: unknown;
  price_cents: number;
  compare_at_cents?: number | null;
  cost_cents?: number | null;
  stock: number;
  status: string;
};

export type MallProduct = {
  id: string;
  merchant_id: string;
  category_id?: string | null;
  brand_id?: string | null;
  freight_template_id?: string | null;
  title: string;
  subtitle?: string | null;
  description?: string | null;
  images: string[];
  status: string;
  sort: number;
  sales: number;
  tax_bps: number;
  tenant_id?: string | null;
  deleted: boolean;
  version: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallProductView = MallProduct & { skus: MallSku[] };

export type MallProductInput = {
  id?: string;
  merchant_id?: string;
  category_id?: string | null;
  brand_id?: string | null;
  freight_template_id?: string | null;
  title: string;
  subtitle?: string | null;
  description?: string | null;
  images: string[];
  status: string;
  sort: number;
  tax_bps: number;
  skus: MallSkuInput[];
};

export type MallOrderItem = {
  id: string;
  order_id: string;
  product_id: string;
  sku_id: string;
  product_title: string;
  sku_code: string;
  spec: unknown;
  unit_price_cents: number;
  quantity: number;
  total_cents: number;
  tax_cents: number;
  refunded_quantity: number;
  created_at_unix_ms: number;
};

export type MallOrderEvent = {
  id: string;
  order_id: string;
  event: string;
  from_status?: string | null;
  to_status?: string | null;
  actor?: string | null;
  note?: string | null;
  created_at_unix_ms: number;
};

export type MallPayment = {
  id: string;
  order_id: string;
  provider: string;
  channel?: string | null;
  amount_cents: number;
  status: string;
  external_no?: string | null;
  paid_at_unix_ms: number;
  created_at_unix_ms: number;
};

export type MallShipment = {
  id: string;
  order_id: string;
  carrier: string;
  tracking_no: string;
  status: string;
  shipped_at_unix_ms: number;
  delivered_at_unix_ms?: number | null;
};

export type MallRefund = {
  id: string;
  order_id: string;
  order_item_id?: string | null;
  amount_cents: number;
  currency: string;
  quantity?: number | null;
  reason: string;
  status: string;
  operator?: string | null;
  note?: string | null;
  created_at_unix_ms: number;
  decided_at_unix_ms?: number | null;
};

export type MallOrder = {
  id: string;
  order_no: string;
  checkout_no: string;
  merchant_id: string;
  buyer_id: string;
  status: string;
  payment_status: string;
  fulfillment_status: string;
  total_cents: number;
  discount_cents: number;
  member_discount_cents: number;
  points_discount_cents: number;
  shipping_cents: number;
  tax_cents: number;
  currency: string;
  payable_cents: number;
  paid_cents: number;
  refunded_cents: number;
  address: unknown;
  remark?: string | null;
  tenant_id?: string | null;
  version: number;
  created_at_unix_ms: number;
  paid_at_unix_ms?: number | null;
  shipped_at_unix_ms?: number | null;
  completed_at_unix_ms?: number | null;
  cancelled_at_unix_ms?: number | null;
};

export type MallOrderView = MallOrder & {
  items: MallOrderItem[];
  events: MallOrderEvent[];
  payments: MallPayment[];
  shipments: MallShipment[];
  refunds: MallRefund[];
};

export type MallCoupon = {
  id: string;
  code: string;
  name: string;
  kind: "fixed" | "percent";
  value: number;
  min_spend_cents: number;
  max_discount_cents?: number | null;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  total_quota: number;
  per_member_limit: number;
  used_count: number;
  status: string;
  currency: string;
  tenant_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallCouponInput = {
  id?: string;
  code: string;
  name: string;
  kind: "fixed" | "percent";
  value: number;
  min_spend_cents: number;
  max_discount_cents?: number | null;
  starts_at_unix_ms: number;
  ends_at_unix_ms: number;
  total_quota: number;
  per_member_limit: number;
  status: string;
  currency: string;
};

export type MallReturnRequest = {
  id: string;
  order_id: string;
  order_item_id: string;
  tenant_id: string;
  member_id: string;
  quantity: number;
  reason: string;
  status: string;
  inspection_note?: string | null;
  refund_id?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallReview = {
  id: string;
  product_id: string;
  order_item_id: string;
  tenant_id: string;
  member_id: string;
  rating: number;
  content: string;
  images: string[];
  status: string;
  reply?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallInvoiceRequest = {
  id: string;
  order_id: string;
  tenant_id: string;
  member_id: string;
  kind: string;
  title: string;
  tax_no?: string | null;
  email?: string | null;
  status: string;
  invoice_url?: string | null;
  note?: string | null;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type MallSalesReportRow = {
  period: string;
  merchant_id: string;
  currency: string;
  orders: number;
  gross_cents: number;
  paid_cents: number;
  refunded_cents: number;
};

export type MallLedgerEntry = {
  id: string;
  merchant_id: string;
  tenant_id?: string | null;
  order_id?: string | null;
  kind: string;
  amount_cents: number;
  settled: boolean;
  settlement_id?: string | null;
  created_at_unix_ms: number;
};

export type MallSettlement = {
  id: string;
  merchant_id: string;
  tenant_id?: string | null;
  period_start: string;
  period_end: string;
  gross_cents: number;
  commission_cents: number;
  refund_cents: number;
  net_cents: number;
  status: string;
  created_at_unix_ms: number;
  paid_at_unix_ms?: number | null;
};

export type MallOrderQuery = {
  page?: number;
  pageSize?: number;
  merchant_id?: string;
  buyer_id?: string;
  status?: string;
  checkout_no?: string;
};

export type MallProductQuery = {
  page?: number;
  pageSize?: number;
  merchant_id?: string;
  category_id?: string;
  status?: string;
  q?: string;
};

function listQuery(query: Record<string, string | number | undefined>): string {
  const qs = new URLSearchParams();
  for (const [key, value] of Object.entries(query)) {
    if (value == null || value === "") continue;
    if (key === "page" || key === "pageSize") {
      qs.set(`pagination[${key}]`, String(value));
    } else {
      qs.set(key, String(value));
    }
  }
  const text = qs.toString();
  return text ? `?${text}` : "";
}

export function createMallApi(client: AdminApiHttpClient) {
  return {
    merchants: () =>
      client.get<
        ListEnvelope<MallMerchant> & { mode: string; default_merchant: string }
      >("/admin/mall/merchants"),
    saveMerchant: (body: MallMerchantInput) =>
      client.post<{ data: MallMerchant }>("/admin/mall/merchants", body),
    categories: () =>
      client.get<ListEnvelope<MallCategory>>("/admin/mall/categories"),
    memberLevels: () =>
      client.get<ListEnvelope<MallMemberLevel>>("/admin/mall/member-levels"),
    saveMemberLevel: (body: MallMemberLevelInput) =>
      client.post<{ data: MallMemberLevel }>(
        "/admin/mall/member-levels",
        body,
      ),
    memberAccounts: () =>
      client.get<ListEnvelope<MallMemberAccountView>>(
        "/admin/mall/member-accounts",
      ),
    brands: () =>
      client.get<ListEnvelope<MallBrand>>("/admin/mall/brands"),
    saveBrand: (body: MallBrandInput) =>
      client.post<{ data: MallBrand }>("/admin/mall/brands", body),
    freightTemplates: () =>
      client.get<ListEnvelope<MallFreightTemplate>>(
        "/admin/mall/freight-templates",
      ),
    saveFreightTemplate: (body: MallFreightTemplateInput) =>
      client.post<{ data: MallFreightTemplate }>(
        "/admin/mall/freight-templates",
        body,
      ),
    saveCategory: (body: MallCategoryInput) =>
      client.post<{ data: MallCategory }>("/admin/mall/categories", body),
    products: (query: MallProductQuery = {}) =>
      client.get<ListEnvelope<MallProductView>>(
        `/admin/mall/products${listQuery({ ...query })}`,
      ),
    saveProduct: (body: MallProductInput) =>
      client.post<{ data: MallProductView }>("/admin/mall/products", body),
    setProductStatus: (id: string, status: string) =>
      client.post<{ data: MallProductView }>(
        `/admin/mall/products/${encodeURIComponent(id)}/status`,
        { status },
      ),
    adjustStock: (skuId: string, delta: number, reason: string) =>
      client.post<{ data: MallSku }>(
        `/admin/mall/inventory/${encodeURIComponent(skuId)}/adjust`,
        { delta, reason },
      ),
    orders: (query: MallOrderQuery = {}) =>
      client.get<ListEnvelope<MallOrderView>>(
        `/admin/mall/orders${listQuery({ ...query })}`,
      ),
    order: (id: string) =>
      client.get<{ data: MallOrderView }>(
        `/admin/mall/orders/${encodeURIComponent(id)}`,
      ),
    payOrder: (
      id: string,
      body: {
        provider: string;
        channel?: string | null;
        external_no?: string | null;
        amount_cents?: number;
      },
    ) =>
      client.post<{ data: MallOrderView }>(
        `/admin/mall/orders/${encodeURIComponent(id)}/pay`,
        body,
      ),
    shipOrder: (id: string, body: { carrier: string; tracking_no: string }) =>
      client.post<{ data: MallOrderView }>(
        `/admin/mall/orders/${encodeURIComponent(id)}/ship`,
        body,
      ),
    deliverOrder: (id: string) =>
      client.post<{ data: MallOrderView }>(
        `/admin/mall/orders/${encodeURIComponent(id)}/deliver`,
        {},
      ),
    cancelOrder: (id: string, note?: string) =>
      client.post<{ data: MallOrderView }>(
        `/admin/mall/orders/${encodeURIComponent(id)}/cancel`,
        { note },
      ),
    refunds: (status?: string, page = 1, pageSize = 50) =>
      client.get<ListEnvelope<MallRefund>>(
        `/admin/mall/refunds${listQuery({ status, page, pageSize })}`,
      ),
    createRefund: (body: {
      order_id: string;
      order_item_id?: string | null;
      amount_cents: number;
      quantity?: number | null;
      reason: string;
    }) => client.post<{ data: MallRefund }>("/admin/mall/refunds", body),
    decideRefund: (id: string, approve: boolean, note?: string) =>
      client.post<{ data: MallRefund }>(
        `/admin/mall/refunds/${encodeURIComponent(id)}/decide`,
        { approve, note },
      ),
    merchantBalance: (merchantId: string) =>
      client.get<{ balance_cents: number; ledger: MallLedgerEntry[] }>(
        `/admin/mall/merchants/${encodeURIComponent(merchantId)}/balance`,
      ),
    coupons: () =>
      client.get<ListEnvelope<MallCoupon>>("/admin/mall/coupons"),
    reviews: (query: { status?: string; product_id?: string; page?: number; pageSize?: number } = {}) =>
      client.get<ListEnvelope<MallReview>>(
        `/admin/mall/reviews${listQuery({ ...query })}`,
      ),
    moderateReview: (id: string, status: string, reply?: string) =>
      client.post<{ data: MallReview }>(
        `/admin/mall/reviews/${encodeURIComponent(id)}/moderate`,
        { status, reply },
      ),
    salesReport: (from: number, to: number) =>
      client.get<{ data: MallSalesReportRow[]; from: number; to: number }>(
        `/admin/mall/reports/sales${listQuery({ from, to })}`,
      ),
    returns: (status?: string) =>
      client.get<ListEnvelope<MallReturnRequest>>(
        `/admin/mall/returns${listQuery({ status })}`,
      ),
    decideReturn: (
      id: string,
      body: { status: string; note?: string; create_refund?: boolean },
    ) =>
      client.post<{ data: MallReturnRequest }>(
        `/admin/mall/returns/${encodeURIComponent(id)}/decide`,
        body,
      ),
    invoices: (status?: string) =>
      client.get<ListEnvelope<MallInvoiceRequest>>(
        `/admin/mall/invoices${listQuery({ status })}`,
      ),
    decideInvoice: (
      id: string,
      status: string,
      invoice_url?: string,
      note?: string,
    ) =>
      client.post<{ data: MallInvoiceRequest }>(
        `/admin/mall/invoices/${encodeURIComponent(id)}/decide`,
        { status, invoice_url, note },
      ),
    saveCoupon: (body: MallCouponInput) =>
      client.post<{ data: MallCoupon }>("/admin/mall/coupons", body),
    flashSales: () =>
      client.get<ListEnvelope<MallFlashSale>>("/admin/mall/flash-sales"),
    saveFlashSale: (body: MallFlashSaleInput) =>
      client.post<{ data: MallFlashSale }>("/admin/mall/flash-sales", body),
    groupActivities: () =>
      client.get<ListEnvelope<MallGroupActivity>>("/admin/mall/group-activities"),
    saveGroupActivity: (body: MallGroupActivityInput) =>
      client.post<{ data: MallGroupActivity }>(
        "/admin/mall/group-activities",
        body,
      ),
    groupRecords: () =>
      client.get<ListEnvelope<MallGroupRecordView>>("/admin/mall/group-records"),
    bargainActivities: () =>
      client.get<ListEnvelope<MallBargainActivity>>(
        "/admin/mall/bargain-activities",
      ),
    saveBargainActivity: (body: MallBargainActivityInput) =>
      client.post<{ data: MallBargainActivity }>(
        "/admin/mall/bargain-activities",
        body,
      ),
    bargainRecords: () =>
      client.get<ListEnvelope<MallBargainRecordView>>(
        "/admin/mall/bargain-records",
      ),
    pointsActivities: () =>
      client.get<ListEnvelope<MallPointsActivity>>("/admin/mall/points-activities"),
    savePointsActivity: (body: MallPointsActivityInput) =>
      client.post<{ data: MallPointsActivity }>(
        "/admin/mall/points-activities",
        body,
      ),
    fullReductions: () =>
      client.get<ListEnvelope<MallFullReduction>>("/admin/mall/full-reductions"),
    saveFullReduction: (body: MallFullReductionInput) =>
      client.post<{ data: MallFullReduction }>(
        "/admin/mall/full-reductions",
        body,
      ),
    settlements: (merchantId?: string) =>
      client.get<ListEnvelope<MallSettlement>>(
        `/admin/mall/settlements${listQuery({ merchant_id: merchantId })}`,
      ),
    settleMerchant: (body: {
      merchant_id: string;
      period_start: string;
      period_end: string;
    }) =>
      client.post<{ data: MallSettlement }>("/admin/mall/settlements", body),
  };
}

export type MallApi = ReturnType<typeof createMallApi>;
