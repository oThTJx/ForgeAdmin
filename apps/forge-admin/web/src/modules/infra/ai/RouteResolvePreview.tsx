import { getAdminTenantContext } from "@/core/auth/tenant-context";
import {
  effectiveTenantForRequest,
  useTenantUiPolicy,
} from "@/core/auth/tenant-mode";
import { Alert, Button, Descriptions, Flex, Form, Input, List, Space, Typography } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { TenantSelect } from "@/ui/TenantSelect";
import { AiCodeValue, AiSection, AiStatusTag } from "./AiUi";
import { aiAdminApi } from "./api";
import { classifyResolveFailure, parseRouteKey } from "./routeKey";
import type { AiRouteResolution } from "./types";

type Props = {
  routeKey?: string;
  tenantId?: string | null;
};

export function RouteResolvePreview({ routeKey, tenantId }: Props) {
  const { t } = useTranslation();
  const tenantUi = useTenantUiPolicy();
  const [form] = Form.useForm<{ route: string; tenant_id?: string }>();
  const [loading, setLoading] = useState(false);
  const [result, setResult] = useState<AiRouteResolution | null>(null);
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
        tenant_id: effectiveTenantForRequest(tenantUi, values.tenant_id),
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
    <AiSection title={t("ai.sectionPreview")} description={t("ai.sectionPreviewHint")}>
      <Space orientation="vertical" style={{ width: "100%" }} size="middle">
        <Form
          form={form}
          layout="vertical"
          initialValues={{
            route: routeKey ?? "",
            tenant_id:
              tenantId ??
              (tenantUi.showTenantControls ? getAdminTenantContext() : undefined),
          }}
          onFinish={(values) => void run(values)}
          requiredMark="optional"
        >
          <div className="fa-ai-filter-grid">
            <Form.Item
              name="route"
              label={t("ai.routeKey")}
              rules={[{ required: true }]}
            >
              <Input data-testid="resolve-route-key" />
            </Form.Item>
            {tenantUi.showTenantControls ? (
              <Form.Item name="tenant_id" label={t("ai.tenantId")}>
                <TenantSelect testId="resolve-tenant-id" />
              </Form.Item>
            ) : null}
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
            title={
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
          <Space
            orientation="vertical"
            size="middle"
            style={{ width: "100%" }}
            data-testid="resolve-success"
          >
            <Descriptions
              size="small"
              column={3}
              items={[
                {
                  key: "control_plane_version",
                  label: t("ai.controlPlaneVersion"),
                  children: result.control_plane_version,
                },
                {
                  key: "route_version",
                  label: t("ai.routeVersion"),
                  children: result.route_version,
                },
                {
                  key: "operation",
                  label: t("ai.operation"),
                  children: result.operation,
                },
              ]}
            />
            <Typography.Text strong>{t("ai.resolveOk")}</Typography.Text>
            <List
              dataSource={result.targets}
              rowKey="deployment_id"
              renderItem={(target) => (
                <List.Item>
                  <Flex
                    justify="space-between"
                    align="center"
                    gap="middle"
                    style={{ width: "100%" }}
                  >
                    <Space orientation="vertical" size={0}>
                      <Space wrap>
                        <Typography.Text strong>{target.alias}</Typography.Text>
                        <AiStatusTag status={target.conformance} />
                      </Space>
                      <Typography.Text type="secondary">
                        {target.connection_id} · {target.upstream_model}
                      </Typography.Text>
                    </Space>
                    <AiCodeValue>{target.adapter}</AiCodeValue>
                  </Flex>
                </List.Item>
              )}
            />
          </Space>
        ) : null}
      </Space>
    </AiSection>
  );
}
