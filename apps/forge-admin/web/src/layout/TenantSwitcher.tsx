import { ApartmentOutlined } from "@ant-design/icons";
import {
  getAdminTenantContext,
  setAdminTenantContext,
  subscribeAdminTenantContext,
} from "@/core/auth/tenant-context";
import { useIdentity } from "@/core/auth/identity";
import { adminQueryKeys } from "@/core/query/keys";
import { queryPolicy } from "@/core/query/policies";
import { client } from "@/runtime/forge-client";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Select, Tooltip, Typography } from "antd";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

type TenantRow = {
  id: string;
  name: string;
  status: "active" | "disabled";
};

export function TenantSwitcher() {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  const { data: identity } = useIdentity();
  const isPlatformAdmin = Boolean(identity?.permissions?.includes("*"));
  const required = identity?.tenant_mode === "required";
  const [value, setValue] = useState<string | undefined>(getAdminTenantContext);

  useEffect(() => subscribeAdminTenantContext(setValue), []);

  useEffect(() => {
    if (!identity) return;
    if (!isPlatformAdmin || !required) {
      setAdminTenantContext(undefined);
    }
  }, [identity, isPlatformAdmin, required]);

  const tenantsQuery = useQuery({
    queryKey: adminQueryKeys.tenants.list(),
    queryFn: async () => {
      const res = await client.get<{ data: TenantRow[] }>("/admin/tenants");
      return res.data ?? [];
    },
    enabled: isPlatformAdmin && required,
    ...queryPolicy.reference,
  });

  const tenants = useMemo(() => tenantsQuery.data ?? [], [tenantsQuery.data]);
  useEffect(() => {
    if (!value || tenants.length === 0) return;
    const selected = tenants.find((tenant) => tenant.id === value);
    if (!selected || selected.status === "disabled") {
      setAdminTenantContext(undefined);
    }
  }, [tenants, value]);

  if (!isPlatformAdmin || !required) return null;

  return (
    <Tooltip title={t("layout.tenantContext")}>
      <Select
        size="small"
        data-testid="tenant-context"
        className="fa-tenant-switcher"
        style={{ minWidth: 160 }}
        popupMatchSelectWidth={false}
        value={value ?? ""}
        loading={tenantsQuery.isFetching}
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
          setAdminTenantContext(next || undefined);
          void queryClient.invalidateQueries();
        }}
      />
    </Tooltip>
  );
}
