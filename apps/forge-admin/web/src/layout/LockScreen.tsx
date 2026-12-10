import { LockOutlined } from "@ant-design/icons";
import { useIdentity } from "@/core/auth/identity";
import { Alert, Button, Form, Input, Typography } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { authApi } from "@/runtime/forge-client";
import { useThemeSettings } from "@/runtime/theme-context";

export function LockScreen() {
  const { t } = useTranslation();
  const { locked, unlock } = useThemeSettings();
  const { data: identity } = useIdentity<{ name?: string }>();
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  if (!locked) return null;

  return (
    <div className="fa-lock-screen" role="dialog" aria-modal="true" aria-label={t("lock.title")}>
      <div className="fa-lock-card">
        <div className="fa-lock-icon" aria-hidden>
          <LockOutlined />
        </div>
        <Typography.Title level={3} className="fa-lock-title">
          {t("lock.title")}
        </Typography.Title>
        <Typography.Paragraph type="secondary" className="fa-lock-hint">
          {t("lock.hint", { name: identity?.name || "admin" })}
        </Typography.Paragraph>
        {error ? (
          <Alert
            type="error"
            showIcon
            closable
            message={error}
            style={{ marginBottom: 16 }}
            onClose={() => setError(null)}
          />
        ) : null}
        <Form
          layout="vertical"
          requiredMark="optional"
          onFinish={async (values: { password: string }) => {
            setBusy(true);
            setError(null);
            try {
              await authApi.reauth(values.password);
              unlock();
            } catch (err) {
              setError((err as Error).message || t("lock.failed"));
            } finally {
              setBusy(false);
            }
          }}
        >
          <Form.Item
            name="password"
            label={t("auth.password")}
            rules={[{ required: true, message: t("auth.passwordRequired") }]}
          >
            <Input.Password
              size="large"
              prefix={<LockOutlined />}
              autoFocus
              autoComplete="current-password"
            />
          </Form.Item>
          <Button type="primary" htmlType="submit" size="large" block loading={busy}>
            {t("lock.unlock")}
          </Button>
        </Form>
      </div>
    </div>
  );
}
