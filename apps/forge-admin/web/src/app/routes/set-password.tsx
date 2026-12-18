import { LockOutlined } from "@ant-design/icons";
import { Alert, Button, Card, Form, Input, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Link, useSearchParams } from "react-router";
import { client } from "@/runtime/forge-client";

type FormValues = { password: string; confirm: string };

export default function SetPasswordPage() {
  const { t } = useTranslation();
  const [params] = useSearchParams();
  const token = params.get("token") ?? "";
  const [form] = Form.useForm<FormValues>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [done, setDone] = useState(false);

  const submit = async () => {
    const values = await form.validateFields();
    if (values.password !== values.confirm) {
      setError(t("auth.passwordMismatch", { defaultValue: "Passwords do not match" }));
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await client.post("/auth/activation/accept", {
        token,
        password: values.password,
      });
      setDone(true);
    } catch (err) {
      setError((err as Error).message);
    } finally {
      setSaving(false);
    }
  };

  return (
    <div
      style={{
        minHeight: "100vh",
        display: "grid",
        placeItems: "center",
        padding: 24,
        background: "var(--ant-color-bg-layout, #f5f5f5)",
      }}
    >
      <Card style={{ width: "min(420px, 100%)" }}>
        <Typography.Title level={3} style={{ marginTop: 0 }}>
          {t("auth.setPassword", { defaultValue: "Set password" })}
        </Typography.Title>
        {done ? (
          <>
            <Alert
              type="success"
              showIcon
              message={t("auth.activationDone", {
                defaultValue: "Password set. You can sign in now.",
              })}
              style={{ marginBottom: 16 }}
            />
            <Link to="/login">{t("auth.backToLogin", { defaultValue: "Sign in" })}</Link>
          </>
        ) : (
          <>
            {!token ? (
              <Alert
                type="warning"
                showIcon
                message={t("auth.activationTokenMissing", {
                  defaultValue: "Activation token is missing.",
                })}
                style={{ marginBottom: 16 }}
              />
            ) : null}
            {error ? (
              <Alert type="error" showIcon message={error} style={{ marginBottom: 16 }} />
            ) : null}
            <Form form={form} layout="vertical" onFinish={() => void submit()}>
              <Form.Item
                name="password"
                label={t("auth.newPassword", { defaultValue: "New password" })}
                rules={[{ required: true, min: 8 }]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Form.Item
                name="confirm"
                label={t("auth.confirmPassword", { defaultValue: "Confirm password" })}
                rules={[{ required: true, min: 8 }]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Button
                type="primary"
                htmlType="submit"
                block
                loading={saving}
                disabled={!token}
              >
                {t("auth.setPassword", { defaultValue: "Set password" })}
              </Button>
            </Form>
          </>
        )}
      </Card>
    </div>
  );
}
