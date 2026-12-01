import {
  LockOutlined,
  SafetyCertificateOutlined,
  SafetyOutlined,
  ThunderboltOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { useLogin } from "@refinedev/core";
import { Alert, Button, Form, Input, Typography } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { client } from "../forge-client";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";

type LoginVars = {
  username: string;
  password: string;
  entry?: string;
  captcha_id?: string;
  captcha_code?: string;
};

type Challenge = { id: string; image_base64: string };

export function LoginPage() {
  const { mutateAsync: login, isPending } = useLogin<LoginVars>();
  const { t } = useTranslation();
  const [error, setError] = useState<string | null>(null);
  const [captchaRequired, setCaptchaRequired] = useState(false);
  const [challenge, setChallenge] = useState<Challenge | null>(null);
  const [advanced, setAdvanced] = useState(false);
  const [form] = Form.useForm();

  const loadCaptcha = useCallback(async () => {
    try {
      setChallenge(await client.get<Challenge>("/auth/captcha"));
    } catch (err) {
      setError((err as Error).message);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    void client
      .get<{ captcha_required: boolean }>("/auth/login-config")
      .then(async (config) => {
        if (cancelled) return;
        setCaptchaRequired(config.captcha_required);
        if (config.captcha_required) await loadCaptcha();
      })
      .catch(() => {
        /* config is advisory; login still reports requirements */
      });
    return () => {
      cancelled = true;
    };
  }, [loadCaptcha]);

  return (
    <div className="fa-login">
      <section className="fa-login-brand">
        <div className="fa-login-orb fa-login-orb-a" />
        <div className="fa-login-orb fa-login-orb-b" />
        <div className="fa-login-brand-inner">
          <div className="fa-login-logo">F</div>
          <Typography.Title level={1} className="fa-login-title">
            Forge Admin
          </Typography.Title>
          <Typography.Paragraph className="fa-login-tagline">
            {t("auth.brandTagline")}
          </Typography.Paragraph>
          <ul className="fa-login-features">
            <li>
              <ThunderboltOutlined /> Rust kernel · compile-time plugins
            </li>
            <li>
              <SafetyOutlined /> RBAC · field & record scope · audit
            </li>
            <li>
              <SafetyCertificateOutlined /> HttpOnly session · captcha · lockout
            </li>
          </ul>
        </div>
        <div className="fa-login-brand-foot">Forge Admin · v0.1</div>
      </section>

      <section className="fa-login-panel">
        <div className="fa-login-lang">
          <LanguageSwitcher />
        </div>
        <div className="fa-login-card">
          <Typography.Title level={2} style={{ marginBottom: 4 }}>
            {t("auth.signInTitle")}
          </Typography.Title>
          <Typography.Paragraph type="secondary" style={{ marginBottom: 24 }}>
            {t("auth.signInSubtitle")}
          </Typography.Paragraph>

          {error ? (
            <Alert type="error" showIcon message={error} style={{ marginBottom: 16 }} closable onClose={() => setError(null)} />
          ) : null}

          <Form
            form={form}
            layout="vertical"
            requiredMark={false}
            onFinish={async (values) => {
              setError(null);
              try {
                await login({
                  username: String(values.username),
                  password: String(values.password),
                  entry: values.entry ? String(values.entry) : "admin",
                  captcha_id: challenge?.id,
                  captcha_code: values.captcha_code ? String(values.captcha_code) : undefined,
                });
              } catch (err) {
                const failure = err as Error & { code?: string };
                setError(
                  captchaRequired && failure.code === "bad_request"
                    ? t("auth.captchaInvalid")
                    : (failure.message ?? t("auth.loginFailed")),
                );
                if (captchaRequired) {
                  form.resetFields(["captcha_code"]);
                  void loadCaptcha();
                }
              }
            }}
          >
            <Form.Item
              name="username"
              label={t("auth.username")}
              rules={[{ required: true, message: t("auth.usernameRequired") }]}
            >
              <Input size="large" prefix={<UserOutlined />} autoComplete="username" />
            </Form.Item>
            <Form.Item
              name="password"
              label={t("auth.password")}
              rules={[{ required: true, message: t("auth.passwordRequired") }]}
            >
              <Input.Password size="large" prefix={<LockOutlined />} autoComplete="current-password" />
            </Form.Item>
            {captchaRequired ? (
              <Form.Item
                name="captcha_code"
                label={t("auth.captcha")}
                rules={[{ required: true, message: t("auth.captchaRequired") }]}
              >
                <Input
                  size="large"
                  prefix={<SafetyOutlined />}
                  autoComplete="off"
                  placeholder={t("auth.captchaPlaceholder")}
                  addonAfter={
                    challenge ? (
                      <img
                        src={`data:image/png;base64,${challenge.image_base64}`}
                        alt={t("auth.captcha")}
                        title={t("auth.captchaRefresh")}
                        onClick={() => void loadCaptcha()}
                        className="fa-captcha"
                      />
                    ) : null
                  }
                />
              </Form.Item>
            ) : null}
            <Button
              type="link"
              size="small"
              style={{ paddingLeft: 0, marginBottom: 8 }}
              onClick={() => setAdvanced((value) => !value)}
            >
              {t("auth.entry")}
            </Button>
            {advanced ? (
              <Form.Item name="entry" label={t("auth.entry")} extra={t("auth.entryHint")}>
                <Input size="large" placeholder="admin" />
              </Form.Item>
            ) : null}
            <Button type="primary" size="large" block htmlType="submit" loading={isPending}>
              {t("auth.login")}
            </Button>
          </Form>

          <div className="fa-login-foot">
            <SafetyCertificateOutlined /> {t("auth.secure")}
          </div>
        </div>
      </section>
    </div>
  );
}
