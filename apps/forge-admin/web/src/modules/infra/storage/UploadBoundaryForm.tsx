import { Alert, Button, Checkbox, Form, InputNumber, Space } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { bytesToMiB, mibToBytes } from "./model";
import type {
  StorageFormat,
  UploadBoundary,
  BoundaryUpdateBody,
} from "./types";

type Props = {
  boundary: UploadBoundary;
  formats: StorageFormat[];
  canManage: boolean;
  saving?: boolean;
  error?: string | null;
  onSave: (body: BoundaryUpdateBody) => Promise<void>;
  onDirtyChange?: (dirty: boolean) => void;
};

export function UploadBoundaryForm({
  boundary,
  formats,
  canManage,
  saving,
  error,
  onSave,
  onDirtyChange,
}: Props) {
  const { t, i18n } = useTranslation();
  const [form] = Form.useForm();
  const [localError, setLocalError] = useState<string | null>(null);
  const locale = i18n.language.startsWith("zh") ? "zh-CN" : "en-US";

  useEffect(() => {
    form.setFieldsValue({
      max_file_mib: bytesToMiB(boundary.max_file_bytes),
      allowed_formats: boundary.allowed_formats,
      max_image_width: boundary.max_image_width,
      max_image_height: boundary.max_image_height,
      max_image_pixels: boundary.max_image_pixels,
      quota_bytes_per_owner: boundary.quota_bytes_per_owner,
      upload_intent_ttl_secs: boundary.upload_intent_ttl_secs,
    });
    setLocalError(null);
    onDirtyChange?.(false);
  }, [boundary, form, onDirtyChange]);

  return (
    <section className="fa-storage-boundary" aria-label={t("storagePolicy.boundaryTitle")}>
      <header className="fa-storage-section-header">
        <div>
          <h2>{t("storagePolicy.boundaryTitle")}</h2>
          <p>{t("storagePolicy.boundaryHint")}</p>
        </div>
        <span className="fa-storage-revision">
          {t("storagePolicy.revision", { revision: boundary.revision })}
        </span>
      </header>

      {(error || localError) && (
        <Alert type="error" showIcon message={error || localError} style={{ marginBottom: 16 }} />
      )}

      <Form
        form={form}
        layout="vertical"
        disabled={!canManage || saving}
        onValuesChange={() => onDirtyChange?.(true)}
        onFinish={async (values) => {
          setLocalError(null);
          try {
            await onSave({
              expected_revision: boundary.revision,
              max_file_bytes: mibToBytes(Number(values.max_file_mib)),
              allowed_formats: values.allowed_formats,
              max_image_width: Number(values.max_image_width),
              max_image_height: Number(values.max_image_height),
              max_image_pixels: Number(values.max_image_pixels),
              quota_bytes_per_owner: Number(values.quota_bytes_per_owner),
              upload_intent_ttl_secs: Number(values.upload_intent_ttl_secs),
            });
            onDirtyChange?.(false);
          } catch (err) {
            setLocalError(err instanceof Error ? err.message : String(err));
          }
        }}
       requiredMark="optional">
        <Form.Item
          name="max_file_mib"
          label={t("storagePolicy.maxFileMiB")}
          rules={[{ required: true, type: "number", min: 0.1 }]}
        >
          <InputNumber min={0.1} step={0.5} style={{ width: "100%" }} />
        </Form.Item>
        <Form.Item
          name="allowed_formats"
          label={t("storagePolicy.allowedFormats")}
          rules={[{ required: true }]}
        >
          <Checkbox.Group
            options={formats.map((format) => ({
              label: format.name[locale] || format.id,
              value: format.id,
            }))}
          />
        </Form.Item>
        <Space wrap size="large">
          <Form.Item
            name="max_image_width"
            label={t("storagePolicy.maxImageWidth")}
            rules={[{ required: true, type: "number", min: 1 }]}
          >
            <InputNumber min={1} style={{ width: 140 }} />
          </Form.Item>
          <Form.Item
            name="max_image_height"
            label={t("storagePolicy.maxImageHeight")}
            rules={[{ required: true, type: "number", min: 1 }]}
          >
            <InputNumber min={1} style={{ width: 140 }} />
          </Form.Item>
          <Form.Item
            name="max_image_pixels"
            label={t("storagePolicy.maxImagePixels")}
            rules={[{ required: true, type: "number", min: 1 }]}
          >
            <InputNumber min={1} style={{ width: 180 }} />
          </Form.Item>
        </Space>
        <Form.Item
          name="quota_bytes_per_owner"
          label={t("storagePolicy.quotaBytes")}
          rules={[{ required: true, type: "number", min: 0 }]}
        >
          <InputNumber min={0} style={{ width: "100%" }} />
        </Form.Item>
        <Form.Item
          name="upload_intent_ttl_secs"
          label={t("storagePolicy.intentTtlSecs")}
          rules={[{ required: true, type: "number", min: 1 }]}
        >
          <InputNumber min={1} style={{ width: "100%" }} />
        </Form.Item>
        {canManage ? (
          <Button type="primary" htmlType="submit" loading={saving}>
            {t("storagePolicy.saveBoundary")}
          </Button>
        ) : null}
      </Form>
    </section>
  );
}
