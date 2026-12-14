import type { AdminApiHttpClient } from "@/core/http/admin-api";
import type { ListEnvelope } from "@/core/platform/types";

export type DistributionRule = {
  tenant_id?: string | null;
  enabled: boolean;
  first_bps: number;
  second_bps: number;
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
  tier: number;
  base_cents: number;
  bps: number;
  amount_cents: number;
  reversed_cents: number;
  status: string;
  available_at_unix_ms: number;
  created_at_unix_ms: number;
  updated_at_unix_ms: number;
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
      page?: number;
      pageSize?: number;
    } = {}) =>
      client.get<ListEnvelope<CommissionRecord>>(
        `/admin/distribution/commissions${query(params)}`,
      ),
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
