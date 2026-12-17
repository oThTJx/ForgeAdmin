import { RequireAuth } from "@/app/auth/require-auth";
import { client } from "@/runtime/forge-client";
import type { ProductOption } from "@/core/platform/types";
import { Button, Card, Flex, Spin, Typography } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";

export default function SelectProductPage() {
  const { t } = useTranslation();
  const [products, setProducts] = useState<ProductOption[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let cancelled = false;
    client
      .get<{ data: ProductOption[] }>("/admin/products/mine")
      .then((res) => {
        if (!cancelled) setProducts(res.data ?? []);
      })
      .catch((err: Error) => {
        if (!cancelled) setError(err.message);
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const pick = async (product: ProductOption) => {
    setBusy(product.id);
    setError(null);
    try {
      const res = await client.post<{ home_path?: string | null }>(
        "/admin/session/product",
        { product_id: product.id },
      );
      window.location.assign(res.home_path ?? product.home_path);
    } catch (err) {
      setError((err as Error).message);
      setBusy(null);
    }
  };

  const label = (product: ProductOption) =>
    product.title_i18n?.["zh-CN"] ?? product.title;

  return (
    <RequireAuth>
      <Flex vertical gap={16} style={{ maxWidth: 720, margin: "48px auto", padding: 24 }}>
        <Typography.Title level={4} style={{ margin: 0 }}>
          {t("selectProduct.title")}
        </Typography.Title>
        <Typography.Paragraph type="secondary" style={{ margin: 0 }}>
          {t("selectProduct.subtitle")}
        </Typography.Paragraph>
        {error ? <Typography.Text type="danger">{error}</Typography.Text> : null}
        {products === null ? (
          <Spin />
        ) : products.length === 0 ? (
          <Typography.Text type="secondary">
            {t("selectProduct.empty")}
          </Typography.Text>
        ) : (
          <Flex wrap gap={16}>
            {products.map((product) => (
              <Card key={product.id} size="small" style={{ minWidth: 220 }}>
                <Flex vertical gap={12}>
                  <Typography.Text strong>{label(product)}</Typography.Text>
                  <Button
                    type="primary"
                    loading={busy === product.id}
                    onClick={() => void pick(product)}
                  >
                    {t("selectProduct.enter")}
                  </Button>
                </Flex>
              </Card>
            ))}
          </Flex>
        )}
      </Flex>
    </RequireAuth>
  );
}
