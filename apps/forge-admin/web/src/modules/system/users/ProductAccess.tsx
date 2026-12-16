import { AppstoreOutlined } from "@ant-design/icons";
import type { AdminRoleRow } from "@/core/http/admin-api";
import type { ProductOption } from "@/core/platform/types";
import { adminQueryKeys } from "@/core/query/keys";
import { client } from "@/runtime/forge-client";
import { useQuery } from "@tanstack/react-query";
import { Button, Modal, Spin, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";

const ROLES_PAGE_SIZE = 200;

/** One role as the product report reads it: identity + product provenance. */
export type ProductAccessRole = Pick<AdminRoleRow, "id" | "product_id">;

/** One resolved row of the report. */
export type ProductAccessLabel = { id: string; label: string };

/**
 * Union of the products carried by the roles a user holds. Order follows the
 * role list (the server's own order), duplicates collapse, and a role without a
 * product contributes nothing. Unknown role ids contribute nothing either: the
 * report only states what the role list proves.
 */
export function productIdsForUser(
  roleIds: readonly string[],
  roles: readonly ProductAccessRole[],
): string[] {
  const held = new Set(roleIds);
  const ids: string[] = [];
  for (const role of roles) {
    if (!held.has(role.id)) continue;
    const productId = role.product_id?.trim();
    if (!productId || ids.includes(productId)) continue;
    ids.push(productId);
  }
  return ids;
}

/**
 * Product titles for the ids the report shows. A session that may not read the
 * product list (or does not carry the product) keeps the id.
 */
export function productAccessLabels(
  productIds: readonly string[],
  products: readonly Pick<ProductOption, "id" | "title" | "title_i18n">[],
  locale: string,
): ProductAccessLabel[] {
  return productIds.map((id) => {
    const product = products.find((item) => item.id === id);
    return { id, label: product?.title_i18n?.[locale] ?? product?.title ?? id };
  });
}

/** Held role ids the session role list does not know in its own scope. */
export function unresolvedRoleIds(
  roleIds: readonly string[],
  roles: readonly ProductAccessRole[],
): string[] {
  const known = new Set(roles.map((role) => role.id));
  return roleIds.filter((id) => !known.has(id));
}

/**
 * Read-only "product access" report of one user.
 *
 * Access follows the roles the user holds: the modal joins `role_ids` of the
 * row with the session role list and shows the union of their `product_id`s.
 * Titles come from the session product entry list (the roles page reads the
 * same source). Roles are the only source of product access.
 *
 * The role list is scoped: a deployment-wide session reads deployment roles
 * while the users list may carry a tenant user whose `role_ids` are that
 * tenant's roles. Unresolvable ids are reported as such instead of being
 * mistaken for "no product access".
 */
export function ProductAccess({ roleIds }: { roleIds: readonly string[] }) {
  const { t, i18n } = useTranslation();
  const [open, setOpen] = useState(false);
  const holdsRoles = roleIds.length > 0;

  const rolesQuery = useQuery({
    queryKey: adminQueryKeys.roles.productAccess(),
    queryFn: async () => {
      const body = await client.get<{ data: AdminRoleRow[]; total: number }>(
        `/admin/roles?pagination[page]=1&pagination[pageSize]=${ROLES_PAGE_SIZE}`,
      );
      return body.data ?? [];
    },
    enabled: open && holdsRoles,
    retry: false,
    staleTime: 60_000,
  });
  const roles = rolesQuery.data ?? [];
  const productIds = productIdsForUser(roleIds, roles);
  const unresolved = unresolvedRoleIds(roleIds, roles);

  const productsQuery = useQuery({
    queryKey: adminQueryKeys.products.mine(),
    queryFn: async () => {
      const body = await client.get<{ data: ProductOption[] }>(
        "/admin/products/mine",
      );
      return body.data ?? [];
    },
    enabled: open && productIds.length > 0,
    retry: false,
    staleTime: 60_000,
  });
  const labels = productAccessLabels(
    productIds,
    productsQuery.data ?? [],
    i18n.language,
  );

  const body = (() => {
    if (!holdsRoles) {
      return (
        <Typography.Text type="secondary">
          {t("users.productAccessNoRoles")}
        </Typography.Text>
      );
    }
    if (rolesQuery.isPending) {
      return <Spin size="small" />;
    }
    if (rolesQuery.isError) {
      return (
        <Typography.Text type="danger">
          {(rolesQuery.error as Error)?.message}
        </Typography.Text>
      );
    }
    const outOfScope =
      unresolved.length > 0 ? (
        <Typography.Text type="secondary">
          {t("users.productAccessOutOfScope", { count: unresolved.length })}
        </Typography.Text>
      ) : null;
    if (unresolved.length === roleIds.length) {
      // None of the held roles exists in the role scope this session reads:
      // the ids name another identity domain's roles.
      return (
        <Typography.Text type="secondary">
          {t("users.productAccessUnresolved")}
        </Typography.Text>
      );
    }
    if (productIds.length > 0 && productsQuery.isPending) {
      return <Spin size="small" />;
    }
    if (labels.length === 0) {
      return (
        <>
          <Typography.Text type="secondary">
            {t("users.productAccessEmpty")}
          </Typography.Text>
          {outOfScope}
        </>
      );
    }
    return (
      <>
        <ul>
          {labels.map((item) => (
            <li key={item.id}>{item.label}</li>
          ))}
        </ul>
        {outOfScope}
      </>
    );
  })();

  return (
    <>
      <Button
        type="link"
        size="small"
        icon={<AppstoreOutlined aria-hidden="true" />}
        onClick={() => setOpen(true)}
      >
        {t("users.productAccess")}
      </Button>
      <Modal
        open={open}
        title={t("users.productAccess")}
        footer={null}
        onCancel={() => setOpen(false)}
        width={480}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary">
          {t("users.productAccessHint")}
        </Typography.Paragraph>
        {body}
      </Modal>
    </>
  );
}
