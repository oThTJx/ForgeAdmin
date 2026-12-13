import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import {
  Alert,
  Button,
  Col,
  Descriptions,
  Drawer,
  Form,
  Input,
  Row,
  Select,
  Space,
  Switch,
  Typography,
} from "antd";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { AiOperationTag, AiSection } from "../AiUi";
import {
  authSchemeLabelKey,
  formatRateLimit,
} from "../presentation";
import {
  connectionDraftFromPreset,
  nextConnectionId,
  type AiPresetDraft,
} from "../presets";
import type { AiConnection } from "../types";
import type { ConnectionSave, ConnectionFormValues } from "./model";

type Props = {
  open: boolean;
  editing: AiConnection | null;
  seedPreset: AiPresetDraft | null;
  presets: AiPresetDraft[];
  existingIds: ReadonlySet<string>;
  saving: boolean;
  onClose: () => void;
  onSubmit: (body: ConnectionSave) => void;
};

function docsHostLabel(url: string): string {
  try {
    return new URL(url).hostname;
  } catch {
    return url;
  }
}

function PresetSummary({ preset }: { preset: AiPresetDraft }) {
  const { t } = useTranslation();
  const docsHost = preset.docs_url ? docsHostLabel(preset.docs_url) : null;
  return (
    <Descriptions
      bordered
      column={1}
      size="small"
      items={[
        {
          key: "base_url",
          label: t("ai.baseUrl"),
          children: preset.default_base_url ? (
            <Typography.Text code copyable={{ text: preset.default_base_url }}>
              {preset.default_base_url}
            </Typography.Text>
          ) : (
            <Typography.Text type="secondary">{t("ai.unset")}</Typography.Text>
          ),
        },
        {
          key: "auth",
          label: t("ai.authSchemeTitle"),
          children: t(authSchemeLabelKey(preset.auth)),
        },
        {
          key: "operations",
          label: t("ai.presetOperations"),
          children:
            preset.suggested_operations.length > 0 ? (
              <Space wrap size={4}>
                {preset.suggested_operations.map((operation) => (
                  <AiOperationTag key={operation} operation={operation} />
                ))}
              </Space>
            ) : (
              <Typography.Text type="secondary">{t("ai.unset")}</Typography.Text>
            ),
        },
        {
          key: "limits",
          label: t("ai.rateLimitDefaults"),
          children: formatRateLimit(preset.rate_limit_defaults),
        },
        {
          key: "docs",
          label: t("ai.officialDocs"),
          children: preset.docs_url ? (
            <Typography.Link
              href={preset.docs_url}
              target="_blank"
              rel="noreferrer"
              aria-label={t("ai.officialDocs")}
            >
              {docsHost}
            </Typography.Link>
          ) : (
            <Typography.Text type="secondary">{t("ai.unset")}</Typography.Text>
          ),
        },
      ]}
    />
  );
}

export function ConnectionEditor({
  open,
  editing,
  seedPreset,
  presets,
  existingIds,
  saving,
  onClose,
  onSubmit,
}: Props) {
  const { t } = useTranslation();
  const [form] = Form.useForm<ConnectionFormValues>();
  const presetsById = new Map(presets.map((preset) => [preset.id, preset]));
  const watchedPresetId = Form.useWatch("preset_id", form);
  const selectedPreset = watchedPresetId
    ? presetsById.get(watchedPresetId) ?? null
    : null;

  useEffect(() => {
    if (!open) return;
    form.resetFields();
    if (editing) {
      form.setFieldsValue({
        preset_id: editing.preset_id ?? null,
        display_name: editing.display_name,
        base_url: editing.base_url,
        enabled: editing.enabled,
      });
      return;
    }
    if (seedPreset) {
      form.setFieldsValue({
        ...connectionDraftFromPreset(seedPreset),
        enabled: true,
      });
      return;
    }
    form.setFieldsValue({
      preset_id: null,
      display_name: "",
      base_url: "",
      enabled: true,
    });
  }, [open, editing, seedPreset, form]);

  const submit = (values: ConnectionFormValues) => {
    const id =
      editing?.id ??
      nextConnectionId(
        values.display_name,
        existingIds,
        values.preset_id ?? "connection",
      );
    onSubmit({
      id,
      preset_id: values.preset_id ?? null,
      display_name: values.display_name.trim(),
      base_url: values.base_url.trim(),
      enabled: values.enabled,
    });
  };

  return (
    <Drawer
      title={editing ? t("ai.editConnection") : t("ai.addConnection")}
      open={open}
      onClose={onClose}
      size={DIALOG_WIDTHS.formDrawer}
      destroyOnHidden
      extra={
        <Space>
          <Button onClick={onClose}>{t("ai.cancel")}</Button>
          <Button type="primary" loading={saving} onClick={() => form.submit()}>
            {t("ai.save")}
          </Button>
        </Space>
      }
    >
      <Form
        form={form}
        layout="vertical"
        onFinish={submit}
        requiredMark="optional"
      >
        <AiSection
          title={t("ai.presetSection")}
          description={t("ai.presetSectionHint")}
        >
          <Form.Item name="preset_id" label={t("ai.preset")}>
            <Select
              allowClear
              showSearch
              optionFilterProp="label"
              placeholder={t("ai.presetCustom")}
              data-testid="connection-preset"
              options={presets.map((preset) => ({
                value: preset.id,
                label: preset.display_name,
              }))}
              onChange={(id?: string) => {
                if (!id) {
                  form.setFieldValue("preset_id", null);
                  return;
                }
                const preset = presetsById.get(id);
                if (preset) {
                  form.setFieldsValue({
                    ...connectionDraftFromPreset(preset),
                    enabled: form.getFieldValue("enabled"),
                  });
                }
              }}
            />
          </Form.Item>
          {selectedPreset ? (
            <Space orientation="vertical" size="middle" style={{ width: "100%" }}>
              <Alert type="info" showIcon message={t("ai.presetFilledHint")} />
              <PresetSummary preset={selectedPreset} />
            </Space>
          ) : null}
        </AiSection>

        <AiSection
          title={t("ai.sectionIdentity")}
          description={t("ai.sectionIdentityHint")}
        >
          <Row gutter={16}>
            <Col xs={24} md={12}>
              <Form.Item
                name="display_name"
                label={t("ai.displayName")}
                rules={[{ required: true }]}
              >
                <Input data-testid="connection-display-name" />
              </Form.Item>
            </Col>
            <Col xs={24} md={12}>
              <Form.Item
                name="enabled"
                label={t("ai.enabled")}
                valuePropName="checked"
              >
                <Switch />
              </Form.Item>
            </Col>
            <Col span={24}>
              <Form.Item
                name="base_url"
                label={t("ai.baseUrl")}
                rules={[
                  { required: true },
                  {
                    pattern: /^https?:\/\//i,
                    message: t("ai.baseUrlInvalid"),
                  },
                ]}
              >
                <Input inputMode="url" data-testid="connection-base-url" />
              </Form.Item>
            </Col>
          </Row>
          <Typography.Text type="secondary">
            {t("ai.connectionTransportHint")}
          </Typography.Text>
        </AiSection>
      </Form>
    </Drawer>
  );
}
