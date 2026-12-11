import { App, Button, Form, Input, Modal, Space } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useIdentity } from "@/core/auth/identity";
import { hasPermission, messagingTemplatesResource } from "@/core/resources/resource-registry";
import { adminApi } from "@/runtime/forge-client";
import { CrudModalPage } from "@/ui/crud/page";

export default function MessagingTemplatesPage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { data: identity } = useIdentity<{ permissions?: string[] }>();
  const permissions = identity?.permissions ?? [];
  const allowPreview = hasPermission(permissions, "messaging.template", "read");
  const allowTestSend = hasPermission(permissions, "messaging.template", "test_send");
  const [previewOpen, setPreviewOpen] = useState(false);
  const [testOpen, setTestOpen] = useState(false);
  const [activeId, setActiveId] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [previewResult, setPreviewResult] = useState<string>("");
  const [previewForm] = Form.useForm<{ variablesJson: string }>();
  const [testForm] = Form.useForm<{ destination: string; variablesJson: string }>();

  function parseVariables(raw: string): Record<string, string> {
    if (!raw.trim()) return {};
    const parsed = JSON.parse(raw) as unknown;
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      throw new Error(t("messaging.variablesJsonInvalid"));
    }
    const out: Record<string, string> = {};
    for (const [key, value] of Object.entries(parsed as Record<string, unknown>)) {
      out[key] = String(value ?? "");
    }
    return out;
  }

  return (
    <>
      <CrudModalPage
        resource={messagingTemplatesResource}
        extraActions={(row) => {
          const id = String(row.id ?? "");
          if (!id) return null;
          return (
            <Space size={0}>
              {allowPreview ? (
                <Button
                  type="link"
                  onClick={() => {
                    setActiveId(id);
                    previewForm.setFieldsValue({
                      variablesJson: '{\n  "code": "123456",\n  "ttl_minutes": "5"\n}',
                    });
                    setPreviewResult("");
                    setPreviewOpen(true);
                  }}
                >
                  {t("messaging.previewTemplate")}
                </Button>
              ) : null}
              {allowTestSend ? (
                <Button
                  type="link"
                  onClick={() => {
                    setActiveId(id);
                    testForm.setFieldsValue({
                      destination: "",
                      variablesJson: '{\n  "code": "123456",\n  "ttl_minutes": "5"\n}',
                    });
                    setTestOpen(true);
                  }}
                >
                  {t("messaging.testSend")}
                </Button>
              ) : null}
            </Space>
          );
        }}
      />

      <Modal
        title={t("messaging.previewTemplate")}
        open={previewOpen}
        onCancel={() => setPreviewOpen(false)}
        confirmLoading={busy}
        onOk={() => {
          void (async () => {
            if (!activeId) return;
            try {
              setBusy(true);
              const values = await previewForm.validateFields();
              const variables = parseVariables(values.variablesJson ?? "");
              const res = await adminApi.previewMessagingTemplate(activeId, { variables });
              setPreviewResult(
                JSON.stringify(
                  {
                    subject: res.subject,
                    text: res.text,
                    html: res.html,
                  },
                  null,
                  2,
                ),
              );
            } catch (e) {
              message.error(e instanceof Error ? e.message : String(e));
            } finally {
              setBusy(false);
            }
          })();
        }}
        okText={t("messaging.preview")}
        destroyOnHidden
      >
        <Form form={previewForm} layout="vertical">
          <Form.Item
            name="variablesJson"
            label={t("messaging.variablesJson")}
            rules={[{ required: true }]}
          >
            <Input.TextArea rows={8} />
          </Form.Item>
        </Form>
        {previewResult ? (
          <pre style={{ maxHeight: 240, overflow: "auto", fontSize: 12 }}>{previewResult}</pre>
        ) : null}
      </Modal>

      <Modal
        title={t("messaging.testSend")}
        open={testOpen}
        onCancel={() => setTestOpen(false)}
        confirmLoading={busy}
        onOk={() => {
          void (async () => {
            if (!activeId) return;
            try {
              setBusy(true);
              const values = await testForm.validateFields();
              const variables = parseVariables(values.variablesJson ?? "");
              await adminApi.testSendMessagingTemplate(activeId, {
                destination: values.destination,
                variables,
              });
              message.success(t("messaging.testSendDone"));
              setTestOpen(false);
            } catch (e) {
              message.error(e instanceof Error ? e.message : String(e));
            } finally {
              setBusy(false);
            }
          })();
        }}
        okText={t("messaging.testSend")}
        destroyOnHidden
      >
        <Form form={testForm} layout="vertical">
          <Form.Item
            name="destination"
            label={t("messaging.testDestination")}
            rules={[{ required: true }]}
          >
            <Input />
          </Form.Item>
          <Form.Item
            name="variablesJson"
            label={t("messaging.variablesJson")}
            rules={[{ required: true }]}
          >
            <Input.TextArea rows={8} />
          </Form.Item>
        </Form>
      </Modal>
    </>
  );
}
