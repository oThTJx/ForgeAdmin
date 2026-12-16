import { AppstoreOutlined } from "@ant-design/icons";
import { adminQueryKeys } from "@/core/query/keys";
import { client } from "@/runtime/forge-client";
import { useQuery } from "@tanstack/react-query";
import { Button, Modal, Spin, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";

/** One product row of the server report (`GET /admin/users/{id}/product-access`). */
export type ProductAccessProduct = {
  id: string;
  title: string;
  title_i18n?: Record<string, string>;
  /** The product catalog no longer knows the id the role points at. */
  unknown?: boolean;
};

/** Server-resolved report: products granted by the user's memberships. */
export type ProductAccessReport = {
  products?: ProductAccessProduct[];
  /** Held role ids their own identity domain cannot resolve (broken data). */
  unresolved_role_ids?: string[];
};

/** One displayed row of the report. */
export type ProductAccessLabel = { id: string; label: string };

/**
 * Titles of the reported products, localized against the session language.
 * A product without a localized title keeps its own title, then the id.
 */
export function productAccessLabels(
  products: readonly ProductAccessProduct[],
  locale: string,
): ProductAccessLabel[] {
  return products.map((product) => ({
    id: product.id,
    label: product.title_i18n?.[locale] ?? product.title ?? product.id,
  }));
}

/**
 * Read-only "product access" report of one user.
 *
 * The server resolves it: it reads the user's memberships and each held role in
 * that role's own identity domain, so a deployment-wide console reports a
 * tenant user's products too. There is no write path — roles are the only
 * source of product access.
 */
export function ProductAccess({ userId }: { userId: string }) {
  const { t, i18n } = useTranslation();
  const [open, setOpen] = useState(false);

  const reportQuery = useQuery({
    queryKey: adminQueryKeys.users.productAccess(userId),
    queryFn: async () => {
      const body = await client.get<{ data: ProductAccessReport }>(
        `/admin/users/${encodeURIComponent(userId)}/product-access`,
      );
      return body.data ?? {};
    },
    enabled: open,
    retry: false,
    staleTime: 60_000,
  });
  const products = reportQuery.data?.products ?? [];
  const unresolved = reportQuery.data?.unresolved_role_ids ?? [];
  const labels = productAccessLabels(products, i18n.language);

  const body = (() => {
    if (reportQuery.isPending) {
      return <Spin size="small" />;
    }
    if (reportQuery.isError) {
      return (
        <Typography.Text type="danger">
          {(reportQuery.error as Error)?.message}
        </Typography.Text>
      );
    }
    // Broken role data is stated, never hidden: some role ids could not be
    // resolved in their domain, so the listed products may be incomplete.
    const unresolvedHint =
      unresolved.length > 0 ? (
        <Typography.Text type="secondary">
          {t("users.productAccessUnresolved", { count: unresolved.length })}
        </Typography.Text>
      ) : null;
    if (labels.length === 0) {
      return (
        <>
          <Typography.Text type="secondary">
            {t("users.productAccessEmpty")}
          </Typography.Text>
          {unresolvedHint}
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
        {unresolvedHint}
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
