import { Alert, Button, Form, Input, Space, Typography } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { AiCodeValue, AiSection } from "./AiUi";
import { aiAdminApi } from "./api";
import { classifyResolveFailure, parseRouteKey } from "./routeKey";

type Props = {
  routeKey?: string;
};

const RESULT_LABELS: Array<[string, string]> = [
  ["route", "ai.routeKey"],
  ["operation", "ai.operation"],
  ["deployment_id", "ai.deployment"],
  ["provider", "ai.provider"],
  ["tenant_id", "ai.tenantId"],
  ["reason", "ai.admissionDecision"],
];

export function RouteResolvePreview({ routeKey }: Props) {
  const { t } = useTranslation();
  const [form] = Form.useForm<{ route: string; tenant_id?: string }>();
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<Record<string, unknown> | null>(null);
  const [failure, setFailure] = useState<{
    kind: ReturnType<typeof classifyResolveFailure>;
    message: string;
  } | null>(null);

  useEffect(() => {
    if (routeKey) form.setFieldValue("route", routeKey);
  }, [form, routeKey]);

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
      const response = await aiAdminApi.resolveRoute(parsed.key, {
        route: parsed.key,
        tenant_id: values.tenant_id || undefined,
      });
      setResult(response);
    } catch (err) {
      const message = err instanceof Error ? err.message : String(err);
      setFailure({ kind: classifyResolveFailure(message), message });
    } finally {
      setLoading(false);
    }
  };

  return (
    <AiSection
      title={t("ai.sectionPreview")}
      description={t("ai.sectionPreviewHint")}
      className="fa-ai-route-preview"
    >
      <Space orientation="vertical" style={{ width: "100%" }} size="middle">
        <Form
          form={form}
          layout="vertical"
          initialValues={{ route: routeKey ?? "" }}
          onFinish={(values) => void run(values)}
         requiredMark="optional">
          <div className="fa-ai-filter-grid">
            <Form.Item
              name="route"
              label={t("ai.routeKey")}
              rules={[{ required: true }]}
            >
              <Input data-testid="resolve-route-key" />
            </Form.Item>
            <Form.Item name="tenant_id" label={t("ai.tenantId")}>
              <Input />
            </Form.Item>
            <div className="fa-ai-filter-actions">
              <Button type="primary" htmlType="submit" loading={loading}>
                {t("ai.resolve")}
              </Button>
            </div>
          </div>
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
          <div className="fa-ai-route-preview-result" data-testid="resolve-success">
            <Typography.Text strong>{t("ai.resolveOk")}</Typography.Text>
            <div className="fa-ai-route-preview-list">
              {RESULT_LABELS.filter(([key]) => result[key] != null).map(([key, label]) => (
                <div key={key} className="fa-ai-route-preview-row">
                  <span>{t(label)}</span>
                  {key === "route" || key === "deployment_id" ? (
                    <AiCodeValue>{String(result[key])}</AiCodeValue>
                  ) : (
                    <span>{String(result[key])}</span>
                  )}
                </div>
              ))}
            </div>
          </div>
        ) : null}
      </Space>
    </AiSection>
  );
}
