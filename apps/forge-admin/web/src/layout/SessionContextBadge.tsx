import { Tag, Tooltip } from "antd";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { sessionScopeTenantId } from "@/core/auth/session-scope";

/** Compact header chip: current shell + tenant (+ product when in product shell). */
export function SessionContextBadge() {
  const { t } = useTranslation();
  const { data: identity } = useIdentity();
  if (!identity) return null;

  const scope = identity.scope ?? "tenant_base";
  const tenantId = sessionScopeTenantId(identity);
  const tenantLabel =
    identity.tenant_name ??
    identity.memberships?.find((row) => row.tenant_id === tenantId)?.name ??
    tenantId;
  const product = (identity.products ?? []).find(
    (row) => row.id === identity.product_id,
  );
  const productLabel =
    product?.title_i18n?.["zh-CN"] ?? product?.title ?? identity.product_id;

  const parts: string[] = [];
  if (scope === "control") {
    parts.push(t("layout.shellControl"));
  } else if (scope === "product") {
    parts.push(t("layout.shellProduct"));
    if (productLabel) parts.push(String(productLabel));
    if (tenantLabel) parts.push(String(tenantLabel));
  } else {
    parts.push(t("layout.shellTenantBase"));
    if (tenantLabel) parts.push(String(tenantLabel));
  }

  const label = parts.filter(Boolean).join(" · ");
  const tip = identity.tenant_product_id
    ? `${label} (${identity.tenant_product_id})`
    : label;
  return (
    <Tooltip title={tip}>
      <Tag
        style={{
          marginInlineEnd: 0,
          maxWidth: 220,
          overflow: "hidden",
          textOverflow: "ellipsis",
          whiteSpace: "nowrap",
        }}
      >
        {label}
      </Tag>
    </Tooltip>
  );
}
