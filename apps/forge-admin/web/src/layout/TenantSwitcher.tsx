import { ApartmentOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { client } from "@/runtime/forge-client";
import type { Identity } from "@/core/platform/types";
import { Select, Tooltip, message } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";

/** Tenant switching belongs to the tenant domain only (multi-membership). */
export function shouldShowTenantSwitcher(identity: Identity | undefined): boolean {
  return identity?.domain === "tenant" && (identity.memberships?.length ?? 0) > 1;
}

type BindTenantResponse = { ok?: boolean; tenant_binding?: { tenant_id?: string } };

export function TenantSwitcher() {
  const { t } = useTranslation();
  const { data: identity } = useIdentity();
  const [switching, setSwitching] = useState(false);
  if (!shouldShowTenantSwitcher(identity)) return null;

  const memberships = identity?.memberships ?? [];
  const binding = identity?.tenant_binding as { tenant_id?: string } | undefined;
  const current = binding?.tenant_id;

  async function bindTenant(next: string) {
    setSwitching(true);
    try {
      await client.post<BindTenantResponse>("/admin/session/tenant", {
        tenant_id: next,
        global: false,
      });
      // The product scope is tenant-specific: re-enter through the picker.
      window.location.assign("/select-product");
    } catch (err) {
      message.error((err as Error).message);
      setSwitching(false);
    }
  }

  return (
    <Tooltip title={t("layout.tenantSwitch", { defaultValue: "切换租户" })}>
      <Select
        size="small"
        className="fa-tenant-switcher"
        value={current}
        loading={switching}
        onChange={(next) => void bindTenant(next)}
        options={memberships.map((membership) => ({
          value: membership.tenant_id,
          label: membership.name ?? membership.tenant_name ?? membership.tenant_id,
        }))}
        suffixIcon={<ApartmentOutlined aria-hidden="true" />}
      />
    </Tooltip>
  );
}
