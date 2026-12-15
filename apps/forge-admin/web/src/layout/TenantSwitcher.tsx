import { ApartmentOutlined } from "@ant-design/icons";
import {
  getAdminTenantContext,
  setAdminTenantContext,
  subscribeAdminTenantContext,
} from "@/core/auth/tenant-context";
import { isPlatformAdmin } from "@/core/auth/tenant-mode";
import { useIdentity } from "@/core/auth/identity";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { client } from "@/runtime/forge-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Select, Tooltip, Typography, message } from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

type TenantRow = {
  id: string;
  name: string;
  status: "active" | "disabled";
};

type BindTenantResponse = {
  ok?: boolean;
  tenant_binding?: { kind?: string; tenant_id?: string };
};

export function TenantSwitcher() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity();
  const platform = isPlatformAdmin(identity);
  const multi = identity?.tenant_mode === "multi";
  const [value, setValue] = useState<string | undefined>(getAdminTenantContext);
  const [switching, setSwitching] = useState(false);

  useEffect(() => subscribeAdminTenantContext(setValue), []);

  useEffect(() => {
    if (!identity) return;
    if (!platform || !multi) {
      setAdminTenantContext(undefined);
      return;
    }
    const binding = identity.tenant_binding as
      | { kind?: string; tenant_id?: string }
      | undefined;
    if (binding?.kind === "tenant" && binding.tenant_id) {
      setAdminTenantContext(binding.tenant_id);
    } else if (binding?.kind === "global") {
      setAdminTenantContext(undefined);
    }
  }, [identity, platform, multi]);

  const tenantsQuery = useQuery({
    queryKey: adminQueryKeys.tenants.list(),
    queryFn: async () => {
      const res = await client.get<{ data: TenantRow[] }>("/admin/tenants");
      return res.data ?? [];
    },
    enabled: platform && multi,
    ...queryPolicy.reference,
  });

  const tenants = useMemo(() => tenantsQuery.data ?? [], [tenantsQuery.data]);

  if (!platform || !multi) return null;

  async function bindTenant(next: string) {
    setSwitching(true);
    try {
      const body =
        next === ""
          ? { global: true }
          : { tenant_id: next, global: false };
      await client.post<BindTenantResponse>("/admin/session/tenant", body);
      setAdminTenantContext(next || undefined);
      await queryClient.invalidateQueries();
    } catch (err) {
      message.error(
        err instanceof Error ? err.message : t("layout.tenantSwitchFailed"),
      );
    } finally {
      setSwitching(false);
    }
  }

  return (
    <Tooltip title={t("layout.tenantContext")}>
      <Select
        size="small"
        data-testid="tenant-context"
        className="fa-tenant-switcher"
        style={{ minWidth: 160 }}
        popupMatchSelectWidth={false}
        value={value ?? ""}
        loading={tenantsQuery.isFetching || switching}
        disabled={switching}
        prefix={<ApartmentOutlined />}
        options={[
          { value: "", label: t("layout.allTenants") },
          ...tenants.map((tenant) => ({
            value: tenant.id,
            label: (
              <span>
                {tenant.name}
                <Typography.Text type="secondary"> · {tenant.id}</Typography.Text>
              </span>
            ),
            disabled: tenant.status === "disabled",
          })),
        ]}
        onChange={(next: string) => {
          void bindTenant(next);
        }}
      />
    </Tooltip>
  );
}
