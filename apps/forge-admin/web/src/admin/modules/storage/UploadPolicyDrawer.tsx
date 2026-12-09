import { Button, Checkbox, Drawer, Form, Input, InputNumber, Space, Switch } from "antd";
import { useEffect } from "react";
import { useTranslation } from "react-i18next";
import { DIALOG_WIDTHS } from "@/admin";
import { bytesToMiB, mibToBytes } from "./model";
import type {
  StorageFormat,
  UpdateUploadPolicyBody,
  UploadPolicyView,
} from "./types";

type Props = {
  open: boolean;
  view: UploadPolicyView | null;
  formats: StorageFormat[];
  saving?: boolean;
  onClose: () => void;
  onSave: (key: string, body: UpdateUploadPolicyBody) => Promise<void>;
};

export function UploadPolicyDrawer({
  open,
  view,
  formats,
  saving,
  onClose,
  onSave,
}: Props) {
  const { t, i18n } = useTranslation();
  const [form] = Form.useForm();
  const policy = view?.policy;

  useEffect(() => {
    if (!policy) return;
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
  }, [form, policy]);

  return (
    <Drawer
      open={open}
      onClose={onClose}
      width={DIALOG_WIDTHS.formDrawerWide}
      title={
        policy
          ? t("storagePolicy.editPolicy", {
              name: i18n.language.startsWith("zh") ? policy.name_zh : policy.name_en,
            })
          : t("storagePolicy.editPolicyTitle")
      }
      destroyOnHidden
      footer={
        <Space>
          <Button onClick={onClose}>{t("common.cancel")}</Button>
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
      {policy ? (
        <Form
          form={form}
          layout="vertical"
          onFinish={async (values) => {
            await onSave(policy.key, {
              expected_revision: policy.revision,
              name_zh: values.name_zh,
              name_en: values.name_en,
              description_zh: values.description_zh,
              description_en: values.description_en,
              enabled: values.enabled,
              overrides: {
                max_file_bytes: values.override_max_file
                  ? mibToBytes(Number(values.max_file_mib))
                  : null,
                allowed_formats: values.override_formats ? values.allowed_formats : null,
                min_image_width: values.min_image_width ?? null,
                min_image_height: values.min_image_height ?? null,
                max_image_width: values.max_image_width ?? null,
                max_image_height: values.max_image_height ?? null,
                max_image_pixels: values.max_image_pixels ?? null,
              },
            });
          }}
        >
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
            <Switch disabled={policy.key === "default"} />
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
                <Form.Item name="max_file_mib" label={t("storagePolicy.maxFileMiB")}>
                  <InputNumber min={0.1} step={0.5} style={{ width: "100%" }} />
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
                <Form.Item name="allowed_formats" label={t("storagePolicy.allowedFormats")}>
                  <Checkbox.Group
                    options={formats.map((format) => ({
                      label:
                        format.name[i18n.language.startsWith("zh") ? "zh-CN" : "en-US"] ||
                        format.id,
                      value: format.id,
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
              <InputNumber min={1} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="max_image_height" label={t("storagePolicy.maxImageHeight")}>
              <InputNumber min={1} style={{ width: 140 }} />
            </Form.Item>
            <Form.Item name="max_image_pixels" label={t("storagePolicy.maxImagePixels")}>
              <InputNumber min={1} style={{ width: 180 }} />
            </Form.Item>
          </Space>
        </Form>
      ) : null}
    </Drawer>
  );
}
