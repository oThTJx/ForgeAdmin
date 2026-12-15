import type { AdminApiHttpClient } from "@/core/http/admin-api";
import type { ListEnvelope } from "@/core/platform/types";

export type CommissionMode = "percent" | "fixed";
export type CommissionKind = "order" | "self" | "invite" | "region";
export type CatalogRuleMode = "inherit" | "percent" | "fixed";
export type CatalogSubjectKind = "product" | "sku";

export type DistributionRule = {
  tenant_id?: string | null;
  enabled: boolean;
  commission_mode: CommissionMode;
  first_bps: number;
  second_bps: number;
  first_cents: number;
  second_cents: number;
  self_purchase_enabled: boolean;
  self_bps: number;
  self_cents: number;
  invite_reward_cents: number;
  region_bps: number;
  region_cents: number;
  max_depth: number;
  frozen_days: number;
  min_withdraw_cents: number;
  withdraw_fee_bps: number;
  updated_at_unix_ms: number;
};

export type DistributionRuleInput = Omit<DistributionRule, "tenant_id" | "updated_at_unix_ms">;

export type Distributor = {
  tenant_id: string;
  member_id: string;
  invite_code: string;
  inviter_id?: string | null;
  depth: number;
  status: string;
  level_id?: string | null;
  level_manual: boolean;
  level_changed_at_unix_ms: number;
  joined_at_unix_ms: number;
};

export type DistributionAccount = {
  tenant_id: string;
  member_id: string;
  frozen_cents: number;
  available_cents: number;
  withdrawn_cents: number;
  version: number;
  updated_at_unix_ms: number;
};

export type DistributorAdminView = {
  distributor: Distributor;
  account: DistributionAccount;
};

export type CommissionRecord = {
  id: string;
  tenant_id: string;
  source_module: string;
  source_id: string;
  buyer_id: string;
  receiver_id: string;
  kind: CommissionKind;
  tier: number;
  level_id?: string | null;
  commission_mode?: CommissionMode | null;
  region_level?: string | null;
  quantity: number;
  base_cents: number;
  bps: number;
  amount_cents: number;
  reversed_cents: number;
  status: string;
  product_id?: string | null;
  sku_id?: string | null;
  available_at_unix_ms: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
};

export type DistributionCatalogRule = {
  id: string;
  tenant_id: string;
  source_module: string;
  subject_kind: CatalogSubjectKind;
  subject_id: string;
  level_id?: string | null;
  enabled: boolean;
  mode: CatalogRuleMode;
  first_bps?: number | null;
  second_bps?: number | null;
  first_cents?: number | null;
  second_cents?: number | null;
  updated_at_unix_ms: number;
};

export type DistributionCatalogInput = {
  source_module: string;
  subject_kind: CatalogSubjectKind;
  subject_id: string;
  level_id?: string | null;
  enabled: boolean;
  mode: CatalogRuleMode;
  first_bps?: number | null;
  second_bps?: number | null;
  first_cents?: number | null;
  second_cents?: number | null;
};

export type DistributionLevel = {
  id: string;
  tenant_id: string;
  name: string;
  rank: number;
  enabled: boolean;
  is_default: boolean;
  first_bps?: number | null;
  second_bps?: number | null;
  first_cents?: number | null;
  second_cents?: number | null;
  self_bps?: number | null;
  self_cents?: number | null;
  invite_reward_cents?: number | null;
  min_commission_cents?: number | null;
  min_team_sales_cents?: number | null;
  min_direct_invites?: number | null;
  min_team_size?: number | null;
  updated_at_unix_ms: number;
};

export type DistributionLevelInput = Omit<
  DistributionLevel,
  "id" | "tenant_id" | "updated_at_unix_ms"
> & { id?: string };

export type RegionLevel = "province" | "city" | "district";

export type RegionAgent = {
  id: string;
  tenant_id: string;
  region_level: RegionLevel;
  region_code: string;
  member_id: string;
  enabled: boolean;
  mode?: CommissionMode | null;
  bps?: number | null;
  cents?: number | null;
  updated_at_unix_ms: number;
};

export type RegionAgentInput = {
  id?: string;
  region_level: RegionLevel;
  region_code: string;
  member_id: string;
  enabled: boolean;
  mode?: CommissionMode | null;
  bps?: number | null;
  cents?: number | null;
};

export type Withdrawal = {
  id: string;
  tenant_id: string;
  member_id: string;
  amount_cents: number;
  fee_cents: number;
  net_cents: number;
  status: string;
  channel: string;
  account_name: string;
  account_no: string;
  operator?: string | null;
  note?: string | null;
  external_ref?: string | null;
  created_at_unix_ms: number;
  decided_at_unix_ms?: number | null;
};

function query(params: Record<string, string | number | undefined>): string {
  const qs = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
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

export function createDistributionApi(client: AdminApiHttpClient) {
  return {
    rule: () => client.get<{ data: DistributionRule }>("/admin/distribution/rule"),
    saveRule: (body: DistributionRuleInput) =>
      client.post<{ data: DistributionRule }>("/admin/distribution/rule", body),
    levels: () => client.get<ListEnvelope<DistributionLevel>>("/admin/distribution/levels"),
    saveLevel: (body: DistributionLevelInput) =>
      client.post<{ data: DistributionLevel }>("/admin/distribution/levels", body),
    deleteLevel: (id: string) =>
      client.del<{ ok: boolean }>(`/admin/distribution/levels/${encodeURIComponent(id)}`),
    setDistributorLevel: (memberId: string, levelId?: string | null) =>
      client.post<{ data: Distributor }>(
        `/admin/distribution/distributors/${encodeURIComponent(memberId)}/level`,
        { level_id: levelId ?? null },
      ),
    reevaluateDistributorLevel: (memberId: string) =>
      client.post<{ data: Distributor }>(
        `/admin/distribution/distributors/${encodeURIComponent(memberId)}/level/reevaluate`,
        {},
      ),
    regionAgents: (params: {
      region_level?: string;
      region_code?: string;
      member_id?: string;
    } = {}) =>
      client.get<ListEnvelope<RegionAgent>>(
        `/admin/distribution/region-agents${query(params)}`,
      ),
    saveRegionAgent: (body: RegionAgentInput) =>
      client.post<{ data: RegionAgent }>("/admin/distribution/region-agents", body),
    deleteRegionAgent: (id: string) =>
      client.del<{ ok: boolean }>(
        `/admin/distribution/region-agents${query({ id })}`,
      ),
    clearDistributorLevel: (memberId: string) =>
      client.post<{ data: Distributor }>(
        `/admin/distribution/distributors/${encodeURIComponent(memberId)}/level/auto`,
        {},
      ),
    distributors: (params: {
      q?: string;
      status?: string;
      member_ids?: string;
      page?: number;
      pageSize?: number;
    } = {}) =>
      client.get<ListEnvelope<DistributorAdminView>>(
        `/admin/distribution/distributors${query(params)}`,
      ),
    commissions: (params: {
      receiver_id?: string;
      status?: string;
      kind?: string;
      source_module?: string;
      source_id_prefix?: string;
      page?: number;
      pageSize?: number;
    } = {}) =>
      client.get<ListEnvelope<CommissionRecord>>(
        `/admin/distribution/commissions${query(params)}`,
      ),
    catalog: (params: {
      source_module?: string;
      subject_kind?: string;
      subject_id?: string;
      level_id?: string;
      page?: number;
      pageSize?: number;
    } = {}) =>
      client.get<ListEnvelope<DistributionCatalogRule>>(
        `/admin/distribution/catalog${query(params)}`,
      ),
    saveCatalog: (body: DistributionCatalogInput) =>
      client.post<{ data: DistributionCatalogRule }>("/admin/distribution/catalog", body),
    deleteCatalog: (params: {
      source_module: string;
      subject_kind: string;
      subject_id: string;
      level_id?: string;
    }) =>
      client.del<{ ok: boolean }>(`/admin/distribution/catalog${query(params)}`),
    withdrawals: (params: {
      member_id?: string;
      status?: string;
      page?: number;
      pageSize?: number;
    } = {}) =>
      client.get<ListEnvelope<Withdrawal>>(
        `/admin/distribution/withdrawals${query(params)}`,
      ),
    decideWithdrawal: (id: string, approve: boolean, note?: string) =>
      client.post<{ data: Withdrawal }>(
        `/admin/distribution/withdrawals/${encodeURIComponent(id)}/decide`,
        { approve, note },
      ),
    payWithdrawal: (id: string, external_ref: string) =>
      client.post<{ data: Withdrawal }>(
        `/admin/distribution/withdrawals/${encodeURIComponent(id)}/pay`,
        { external_ref },
      ),
  };
}

export type DistributionApi = ReturnType<typeof createDistributionApi>;
