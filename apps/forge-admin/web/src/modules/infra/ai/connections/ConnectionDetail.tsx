import {
  DeleteOutlined,
  EditOutlined,
  ThunderboltOutlined,
} from "@ant-design/icons";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import {
  Button,
  Col,
  Descriptions,
  Drawer,
  Form,
  InputNumber,
  Popconfirm,
  Row,
  Space,
  Tag,
  Typography,
} from "antd";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import {
  AiCodeValue,
  AiSection,
  AiStatusTag,
} from "../AiUi";
import { CredentialPool } from "../CredentialPool";
import { formatRateLimit } from "../presentation";
import type { AiPresetDraft } from "../presets";
import type { AiConnection, AiRateLimitPolicy } from "../types";
import { admissionPolicyId, type PolicyFormValues } from "./model";

type Props = {
  connection: AiConnection;
  preset: AiPresetDraft | null;
  policy: AiRateLimitPolicy | null;
  policyUsage: number;
  savingPolicy: boolean;
  testing: boolean;
  deleting: boolean;
  readOnly?: boolean;
  onClose: () => void;
  onEdit: () => void;
  onTest: () => void;
  onDelete: () => void;
  onSavePolicy: (values: PolicyFormValues) => void;
};

export function ConnectionDetail({
  connection,
  preset,
  policy,
  policyUsage,
  savingPolicy,
  testing,
  deleting,
  readOnly = false,
  onClose,
  onEdit,
  onTest,
  onDelete,
  onSavePolicy,
}: Props) {
  const { t } = useTranslation();
  const [policyForm] = Form.useForm<PolicyFormValues>();
  const policyId = admissionPolicyId(connection.id);

  useEffect(() => {
    policyForm.setFieldsValue({
      requests_per_minute: policy?.requests_per_minute ?? undefined,
      tokens_per_minute: policy?.tokens_per_minute ?? undefined,
      max_concurrency: policy?.max_concurrency ?? undefined,
    });
  }, [connection.id, policy, policyForm]);

  return (
    <Drawer
      title={connection.display_name}
      open
      onClose={onClose}
      size={DIALOG_WIDTHS.detailDrawer}
      destroyOnHidden
      extra={
        <Space>
          <Button
            icon={<ThunderboltOutlined />}
            loading={testing}
            disabled={readOnly}
            onClick={onTest}
          >
            {t("ai.test")}
          </Button>
          <Button
            icon={<EditOutlined aria-hidden />}
            disabled={readOnly}
            onClick={onEdit}
          >
            {t("common.edit")}
          </Button>
          <Popconfirm
            title={t("ai.deleteConnectionConfirm")}
            okText={t("common.delete")}
            okButtonProps={{ danger: true }}
            onConfirm={onDelete}
            disabled={readOnly}
          >
            <Button
              danger
              icon={<DeleteOutlined aria-hidden />}
              loading={deleting}
              disabled={readOnly}
            >
              {t("common.delete")}
            </Button>
          </Popconfirm>
        </Space>
      }
    >
      <Space orientation="vertical" style={{ width: "100%" }} size="large">
        <Descriptions
          bordered
          size="small"
          column={{ xs: 1, sm: 2 }}
          items={[
            {
              key: "provider",
              label: t("ai.provider"),
              children: preset?.display_name ?? t("ai.customConnection"),
            },
            {
              key: "id",
              label: t("ai.resourceId"),
              children: <AiCodeValue>{connection.id}</AiCodeValue>,
            },
            {
              key: "status",
              label: t("ai.status"),
              children: (
                <AiStatusTag
                  status={connection.enabled ? "enabled" : "disabled"}
                  text={connection.enabled ? t("ai.enabled") : t("ai.disabled")}
                />
              ),
            },
            {
              key: "base_url",
              label: t("ai.baseUrl"),
              children: (
                <Typography.Text code copyable={{ text: connection.base_url }}>
                  {connection.base_url}
                </Typography.Text>
              ),
            },
            {
              key: "rate_limit",
              label: t("ai.connectionRateLimit"),
              children: (
                <span data-testid="connection-rate-limit">
                  {formatRateLimit(policy ?? preset?.rate_limit_defaults)}
                </span>
              ),
            },
            {
              key: "policy",
              label: t("ai.policyIdLabel"),
              children: (
                <Space wrap size={4}>
                  <AiCodeValue>{policyId}</AiCodeValue>
                  {policy ? (
                    <Tag color={policyUsage > 0 ? "success" : "warning"}>
                      {policyUsage > 0
                        ? t("ai.policyUsedBy", { count: policyUsage })
                        : t("ai.policyUnbound")}
                    </Tag>
                  ) : (
                    <Tag>{t("ai.unset")}</Tag>
                  )}
                </Space>
              ),
            },
          ]}
        />
        <AiSection
          title={t("ai.sectionCredentials")}
          description={t("ai.sectionCredentialsHint")}
        >
          <CredentialPool connectionId={connection.id} readOnly={readOnly} />
        </AiSection>
        <AiSection
          title={t("ai.admissionPolicyTitle")}
          description={t("ai.admissionPolicyHint", { policy: policyId })}
          extra={policy ? <Tag>v{policy.version}</Tag> : null}
        >
          <Form
            form={policyForm}
            layout="vertical"
            onFinish={onSavePolicy}
            requiredMark="optional"
          >
            <Row gutter={16}>
              <Col xs={24} sm={8}>
                <Form.Item name="requests_per_minute" label={t("ai.rpm")}>
                  <InputNumber style={{ width: "100%" }} min={1} />
                </Form.Item>
              </Col>
              <Col xs={24} sm={8}>
                <Form.Item name="tokens_per_minute" label={t("ai.tpm")}>
                  <InputNumber style={{ width: "100%" }} min={1} />
                </Form.Item>
              </Col>
              <Col xs={24} sm={8}>
                <Form.Item name="max_concurrency" label={t("ai.concurrency")}>
                  <InputNumber style={{ width: "100%" }} min={1} />
                </Form.Item>
              </Col>
            </Row>
            <Button
              type="primary"
              htmlType="submit"
              loading={savingPolicy}
              disabled={readOnly}
            >
              {t("ai.savePolicy")}
            </Button>
          </Form>
        </AiSection>
      </Space>
    </Drawer>
  );
}
