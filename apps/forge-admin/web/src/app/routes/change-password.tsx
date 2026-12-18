import { LockOutlined } from "@ant-design/icons";
import { Alert, Button, Card, Form, Input, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Navigate, useNavigate } from "react-router";
import { RequireAuth } from "@/app/auth/require-auth";
import { postLoginPath } from "@/core/auth/post-login-nav";
import { invalidateBoundMe } from "@/core/auth/identity-query";
import { useAuth } from "@/runtime/auth/auth-provider";
import { authApi } from "@/runtime/forge-client";

type FormValues = {
  old_password: string;
  new_password: string;
  confirm_password: string;
};

function ChangePasswordForm() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const { identity, refetch, logout } = useAuth();
  const [form] = Form.useForm<FormValues>();
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);

  if (identity && !identity.must_change_password) {
    return <Navigate to={postLoginPath(identity)} replace />;
  }

  const onSubmit = async () => {
    const values = await form.validateFields();
    if (values.new_password !== values.confirm_password) {
      setError(t("auth.passwordMismatch", { defaultValue: "Passwords do not match" }));
      return;
    }
    setSaving(true);
    setError(null);
    try {
      await authApi.changePassword(values.old_password, values.new_password);
      invalidateBoundMe();
      refetch();
      const me = await authApi.me();
      navigate(postLoginPath(me), { replace: true });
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
          {t("auth.changePassword")}
        </Typography.Title>
        <Typography.Paragraph type="secondary">
          {t("auth.mustChangePasswordHint", {
            defaultValue: "You must set a new password before continuing.",
          })}
        </Typography.Paragraph>
        {error ? <Alert type="error" showIcon message={error} style={{ marginBottom: 16 }} /> : null}
        <Form form={form} layout="vertical" onFinish={() => void onSubmit()}>
          <Form.Item
            name="old_password"
            label={t("auth.oldPassword", { defaultValue: "Current password" })}
            rules={[{ required: true }]}
          >
            <Input.Password prefix={<LockOutlined />} autoComplete="current-password" />
          </Form.Item>
          <Form.Item
            name="new_password"
            label={t("auth.newPassword", { defaultValue: "New password" })}
            rules={[{ required: true, min: 8 }]}
          >
            <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
          </Form.Item>
          <Form.Item
            name="confirm_password"
            label={t("auth.confirmPassword", { defaultValue: "Confirm password" })}
            rules={[{ required: true, min: 8 }]}
          >
            <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
          </Form.Item>
          <Button type="primary" htmlType="submit" block loading={saving}>
            {t("auth.changePassword")}
          </Button>
          <Button type="link" block style={{ marginTop: 8 }} onClick={() => void logout()}>
            {t("auth.logout", { defaultValue: "Sign out" })}
          </Button>
        </Form>
      </Card>
    </div>
  );
}

export default function ChangePasswordPage() {
  return (
    <RequireAuth>
      <ChangePasswordForm />
    </RequireAuth>
  );
}
