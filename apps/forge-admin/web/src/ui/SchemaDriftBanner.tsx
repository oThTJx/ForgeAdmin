import { Alert, Button, Space, Typography } from "antd";
import { useTranslation } from "react-i18next";
import { useSchemaDrift } from "@/core/resources/schema-drift-context";

/** Top-of-shell banner when `/admin/meta` checksum ≠ committed artifact. */
export function SchemaDriftBanner() {
  const { t } = useTranslation();
  const { drifted, status, loading, refresh } = useSchemaDrift();
  if (loading || !drifted || !status) return null;

  return (
    <Alert
      type="error"
      showIcon
      banner
      className="fa-schema-drift-banner"
      message={t("schema.driftTitle")}
      description={
        <Space orientation="vertical" size={4}>
          <Typography.Text>
            {t("schema.driftBody", {
              expected: status.expected,
              actual: status.actual ?? "—",
            })}
          </Typography.Text>
          {status.error ? (
            <Typography.Text type="secondary">{status.error}</Typography.Text>
          ) : null}
          <Typography.Text type="secondary">
            {t("schema.driftHint")}
          </Typography.Text>
          <Button size="small" onClick={() => void refresh()}>
            {t("schema.driftRetry")}
          </Button>
        </Space>
      }
    />
  );
}
