import { useIdentity } from "@/core/auth/identity";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { client } from "@/runtime/forge-client";
import { useQuery } from "@tanstack/react-query";
import { Select } from "antd";
import type { CSSProperties } from "react";
import { useTranslation } from "react-i18next";

export type TenantOption = {
  id: string;
  name: string;
  status: "active" | "disabled";
};

/** Platform tenants for scoped admin forms; shared TanStack Query cache. */
export function useTenants() {
  const { data: identity } = useIdentity();
  const isPlatformAdmin = Boolean(identity?.permissions?.includes("*"));
  const query = useQuery({
    queryKey: adminQueryKeys.tenants.list(),
    queryFn: async () => {
      const res = await client.get<{ data: TenantOption[] }>("/admin/tenants");
      return res.data ?? [];
    },
    enabled: isPlatformAdmin,
    ...queryPolicy.reference,
  });
  return { ...query, isPlatformAdmin };
}

export function TenantSelect({
  value,
  onChange,
  placeholder,
  style,
  disabled,
  testId,
}: {
  value?: string;
  onChange?: (value: string | undefined) => void;
  placeholder?: string;
  style?: CSSProperties;
  disabled?: boolean;
  testId?: string;
}) {
  const { t } = useTranslation();
  const { data, isFetching } = useTenants();
  return (
    <Select
      data-testid={testId}
      allowClear
      showSearch
      optionFilterProp="label"
      value={value || undefined}
      onChange={(next) => onChange?.(next || undefined)}
      placeholder={placeholder ?? t("ai.tenantId")}
      loading={isFetching}
      disabled={disabled}
      style={style}
      options={(data ?? []).map((tenant) => ({
        value: tenant.id,
        label:
          tenant.status === "disabled"
            ? `${tenant.name} (${t("common.disabled")})`
            : tenant.name,
      }))}
    />
  );
}
