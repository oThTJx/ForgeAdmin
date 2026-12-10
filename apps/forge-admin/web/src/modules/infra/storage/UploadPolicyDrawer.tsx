import {
  App,
  Button,
  Checkbox,
  Drawer,
  Form,
  Input,
  InputNumber,
  Space,
  Switch,
} from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/core/platform/dialogs";
import { bytesToMiB, mibToBytes } from "./model";
import type {
  CreateUploadPolicyBody,
  StorageFormat,
  UploadBoundary,
  UpdateUploadPolicyBody,
  UploadPolicyView,
} from "./types";

type Props = {
  open: boolean;
  view: UploadPolicyView | null;
  creating?: boolean;
  boundary: UploadBoundary;
  formats: StorageFormat[];
  saving?: boolean;
  onClose: () => void;
  onCreate: (body: CreateUploadPolicyBody) => Promise<void>;
  onSave: (key: string, body: UpdateUploadPolicyBody) => Promise<void>;
};

type PolicyFormValues = {
  key?: string;
  name_zh: string;
  name_en: string;
  description_zh?: string;
  description_en?: string;
  enabled: boolean;
  override_max_file?: boolean;
  max_file_mib?: number;
  override_formats?: boolean;
  allowed_formats?: string[];
  min_image_width?: number;
  min_image_height?: number;
  max_image_width?: number;
  max_image_height?: number;
  max_image_pixels?: number;
};

export function UploadPolicyDrawer({
  open,
  view,
  creating = false,
  boundary,
  formats,
  saving,
  onClose,
  onCreate,
  onSave,
}: Props) {
  const { t, i18n } = useTranslation();
  const { modal } = App.useApp();
  const [form] = Form.useForm<PolicyFormValues>();
  const [dirty, setDirty] = useState(false);
  const policy = view?.policy;
  const boundaryFormats = new Set(boundary.allowed_formats.map(String));

  useEffect(() => {
    if (!open) return;
    setDirty(false);
    if (!policy) {
      form.resetFields();
      form.setFieldsValue({ enabled: true });
      return;
    }
    form.setFieldsValue({
      name_zh: policy.name_zh,
      name_en: policy.name_en,
      description_zh: policy.description_zh,
      description_en: policy.description_en,
      enabled: policy.enabled,
      override_max_file: policy.overrides.max_file_bytes != null,
      max_file_mib:
        policy.overrides.max_file_bytes != null
          ? bytesToMiB(policy.overrides.max_file_bytes)
          : undefined,
      override_formats: policy.overrides.allowed_formats != null,
      allowed_formats: policy.overrides.allowed_formats ?? [],
      min_image_width: policy.overrides.min_image_width ?? undefined,
      min_image_height: policy.overrides.min_image_height ?? undefined,
      max_image_width: policy.overrides.max_image_width ?? undefined,
      max_image_height: policy.overrides.max_image_height ?? undefined,
      max_image_pixels: policy.overrides.max_image_pixels ?? undefined,
    });
  }, [form, open, policy]);

  const requestClose = () => {
    if (!dirty) {
      onClose();
      return;
    }
    modal.confirm({
      title: t("storagePolicy.unsavedTitle"),
      content: t("storagePolicy.unsavedBody"),
      okText: t("storagePolicy.leaveWithoutSaving"),
      cancelText: t("common.cancel"),
      onOk: onClose,
    });
  };

  const overrides = (values: PolicyFormValues) => ({
    max_file_bytes: values.override_max_file
      ? mibToBytes(Number(values.max_file_mib))
      : null,
    allowed_formats: values.override_formats ? values.allowed_formats : null,
    min_image_width: values.min_image_width ?? null,
    min_image_height: values.min_image_height ?? null,
    max_image_width: values.max_image_width ?? null,
    max_image_height: values.max_image_height ?? null,
    max_image_pixels: values.max_image_pixels ?? null,
  });

  return (
    <Drawer
      open={open}
      onClose={requestClose}
      width={DIALOG_WIDTHS.formDrawerWide}
      title={
        policy
          ? t("storagePolicy.editPolicy", {
              name: i18n.language.startsWith("zh") ? policy.name_zh : policy.name_en,
            })
          : t("storagePolicy.createPolicyTitle")
      }
      forceRender
      footer={
        <Space>
          <Button onClick={requestClose}>{t("common.cancel")}</Button>
          <Button
            type="primary"
            loading={saving}
            onClick={() => form.submit()}
          >
            {t("common.save")}
          </Button>
        </Space>
      }
    >
      {policy || creating ? (
        <Form
          form={form}
          layout="vertical"
          onValuesChange={() => setDirty(true)}
          onFinish={async (values) => {
            if (policy) {
              await onSave(policy.key, {
                expected_revision: policy.revision,
                name_zh: values.name_zh,
                name_en: values.name_en,
                description_zh: values.description_zh ?? "",
                description_en: values.description_en ?? "",
                enabled: values.enabled,
                overrides: overrides(values),
              });
            } else {
              await onCreate({
                key: values.key ?? "",
                name_zh: values.name_zh,
                name_en: values.name_en,
                description_zh: values.description_zh ?? "",
                description_en: values.description_en ?? "",
                enabled: values.enabled,
                overrides: overrides(values),
              });
            }
            setDirty(false);
          }}
         requiredMark="optional">
          {creating ? (
            <Form.Item
              name="key"
              label={t("storagePolicy.policyKey")}
              extra={t("storagePolicy.policyKeyHint")}
              rules={[
                { required: true },
                {
                  pattern: /^[a-z][a-z0-9._-]{0,63}$/,
                  message: t("storagePolicy.policyKeyInvalid"),
                },
              ]}
            >
              <Input autoComplete="off" />
            </Form.Item>
          ) : null}
          <Form.Item name="name_zh" label={t("storagePolicy.nameZh")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="name_en" label={t("storagePolicy.nameEn")} rules={[{ required: true }]}>
            <Input />
          </Form.Item>
          <Form.Item name="description_zh" label={t("storagePolicy.descriptionZh")}>
            <Input.TextArea rows={2} />
          </Form.Item>
          <Form.Item name="description_en" label={t("storagePolicy.descriptionEn")}>
            <Input.TextArea rows={2} />
          </Form.Item>
          <Form.Item name="enabled" label={t("storagePolicy.enabled")} valuePropName="checked">
            <Switch disabled={policy?.key === "default"} />
          </Form.Item>
          <Form.Item
            name="override_max_file"
            label={t("storagePolicy.overrideMaxFile")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item shouldUpdate noStyle>
            {() =>
              form.getFieldValue("override_max_file") ? (
                <Form.Item
                  name="max_file_mib"
                  label={t("storagePolicy.maxFileMiB")}
                  rules={[{ required: true, type: "number", min: 0.1 }]}
                >
                  <InputNumber
                    min={0.1}
                    max={bytesToMiB(boundary.max_file_bytes)}
                    step={0.5}
                    style={{ width: "100%" }}
                  />
                </Form.Item>
              ) : null
            }
          </Form.Item>
          <Form.Item
            name="override_formats"
            label={t("storagePolicy.overrideFormats")}
            valuePropName="checked"
          >
            <Switch />
          </Form.Item>
          <Form.Item shouldUpdate noStyle>
            {() =>
              form.getFieldValue("override_formats") ? (
                <Form.Item
                  name="allowed_formats"
                  label={t("storagePolicy.allowedFormats")}
                  rules={[{ required: true, type: "array", min: 1 }]}
                >
                  <Checkbox.Group
                    options={formats.map((format) => ({
                      label:
                        format.name[i18n.language.startsWith("zh") ? "zh-CN" : "en-US"] ||
                        format.id,
                      value: format.id,
                      disabled: !boundaryFormats.has(String(format.id)),
                    }))}
                  />
                </Form.Item>
              ) : null
            }
          </Form.Item>
          <Space wrap size="large">
            <Form.Item name="min_image_width" label={t("storagePolicy.minImageWidth")}>
              <InputNumber min={1} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="min_image_height" label={t("storagePolicy.minImageHeight")}>
              <InputNumber min={1} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="max_image_width" label={t("storagePolicy.maxImageWidth")}>
              <InputNumber
                min={1}
                max={boundary.max_image_width}
                style={{ width: 140 }}
              />
            </Form.Item>
            <Form.Item name="max_image_height" label={t("storagePolicy.maxImageHeight")}>
              <InputNumber
                min={1}
                max={boundary.max_image_height}
                style={{ width: 140 }}
              />
            </Form.Item>
            <Form.Item name="max_image_pixels" label={t("storagePolicy.maxImagePixels")}>
              <InputNumber
                min={1}
                max={boundary.max_image_pixels}
                style={{ width: 180 }}
              />
            </Form.Item>
          </Space>
        </Form>
      ) : null}
    </Drawer>
  );
}
