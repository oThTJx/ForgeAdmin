import { useIdentity } from "@/core/auth/identity";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import type { TenantRow } from "@/core/platform/types";
import { client } from "@/runtime/forge-client";
import { useQuery } from "@tanstack/react-query";
import { Select } from "antd";
import { useTranslation } from "react-i18next";

/**
 * Tenant is a data dimension on platform-domain pages, not a session context.
 * Tenant-domain sessions never see this control (their own tenant is forced).
 */
export function TenantFilter({
  value,
  onChange,
}: {
  value?: string;
  onChange: (tenantId?: string) => void;
}) {
  const { t } = useTranslation();
  const { data: identity } = useIdentity();
  const visible = identity?.domain === "platform";
  const tenants = useQuery({
    queryKey: adminQueryKeys.tenants.list(),
    queryFn: async () => {
      const body = await client.get<{ data: TenantRow[] }>("/admin/tenants");
      return body.data ?? [];
    },
    enabled: visible,
    ...queryPolicy.reference,
  });
  if (!visible) return null;
  return (
    <Select
      allowClear
      showSearch
      optionFilterProp="label"
      style={{ minWidth: 180 }}
      placeholder={t("filter.tenantAll", { defaultValue: "全部租户" })}
      value={value}
      onChange={(next?: string) => onChange(next || undefined)}
      options={(tenants.data ?? []).map((tenant) => ({
        value: tenant.id,
        label: tenant.name,
      }))}
    />
  );
}
