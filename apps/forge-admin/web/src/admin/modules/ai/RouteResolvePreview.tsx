import { Alert, Button, Form, Input, Space, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { aiAdminApi } from "./api";
import { classifyResolveFailure, parseRouteKey } from "./routeKey";

type Props = {
  routeKey?: string;
};

export function RouteResolvePreview({ routeKey }: Props) {
  const { t } = useTranslation();
  const [form] = Form.useForm<{ route: string; tenant_id?: string }>();
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<Record<string, unknown> | null>(null);
  const [failure, setFailure] = useState<{
    kind: ReturnType<typeof classifyResolveFailure>;
    message: string;
  } | null>(null);

  const run = async (values: { route: string; tenant_id?: string }) => {
    const parsed = parseRouteKey(values.route.trim());
    if (!parsed.ok) {
      setResult(null);
      setFailure({ kind: "other", message: t(`ai.routeKeyError.${parsed.code}`) });
      return;
    }
    setLoading(true);
    setFailure(null);
    setResult(null);
    try {
      const res = await aiAdminApi.resolveRoute(parsed.key, {
        route: parsed.key,
        tenant_id: values.tenant_id || undefined,
      });
      setResult(res);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setFailure({ kind: classifyResolveFailure(message), message });
    } finally {
      setLoading(false);
    }
  };

  return (
    <Space direction="vertical" style={{ width: "100%" }} size="middle">
      <Typography.Title level={5}>{t("ai.resolvePreview")}</Typography.Title>
      <Form
        form={form}
        layout="inline"
        initialValues={{ route: routeKey ?? "" }}
        onFinish={(v) => void run(v)}
      >
        <Form.Item name="route" label={t("ai.routeKey")} rules={[{ required: true }]}>
          <Input data-testid="resolve-route-key" style={{ width: 240 }} />
        </Form.Item>
        <Form.Item name="tenant_id" label={t("ai.tenantId")}>
          <Input style={{ width: 160 }} />
        </Form.Item>
        <Button type="primary" htmlType="submit" loading={loading}>
          {t("ai.resolve")}
        </Button>
      </Form>
      {failure ? (
        <Alert
          type={failure.kind === "credential_cooldown" ? "warning" : "error"}
          showIcon
          data-testid={`resolve-failure-${failure.kind}`}
          message={
            failure.kind === "capability"
              ? t("ai.resolveCapabilityFail")
              : failure.kind === "credential_cooldown"
                ? t("ai.resolveCredentialCooldown")
                : t("ai.resolveOtherFail")
          }
          description={failure.message}
        />
      ) : null}
      {result ? (
        <Alert
          type="success"
          showIcon
          data-testid="resolve-success"
          message={t("ai.resolveOk")}
          description={
            <Typography.Paragraph>
              <pre style={{ margin: 0, whiteSpace: "pre-wrap" }}>
                {JSON.stringify(result, null, 2)}
              </pre>
            </Typography.Paragraph>
          }
        />
      ) : null}
    </Space>
  );
}
