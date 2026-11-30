import { LockOutlined, SafetyOutlined, UserOutlined } from "@ant-design/icons";
import { LoginFormPage, ProFormText } from "@ant-design/pro-components";
import { useLogin } from "@refinedev/core";
import { Form, theme } from "antd";
import { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";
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
  const { mutateAsync: login } = useLogin<LoginVars>();
  const [error, setError] = useState<string | null>(null);
  const [captchaRequired, setCaptchaRequired] = useState(false);
  const [challenge, setChallenge] = useState<Challenge | null>(null);
  const [form] = Form.useForm();
  const { token } = theme.useToken();
  const { t } = useTranslation();

  const loadCaptcha = useCallback(async () => {
    try {
      setChallenge(await api<Challenge>("/auth/captcha"));
    } catch (e) {
      setError((e as Error).message);
    }
  }, []);

  useEffect(() => {
    let cancelled = false;
    void api<{ captcha_required: boolean }>("/auth/login-config")
      .then(async (cfg) => {
        if (cancelled) return;
        setCaptchaRequired(cfg.captcha_required);
        if (cfg.captcha_required) await loadCaptcha();
      })
      .catch(() => {
        /* config is advisory; login still reports requirements */
      });
    return () => {
      cancelled = true;
    };
  }, [loadCaptcha]);

  return (
    <div
      style={{
        height: "100vh",
        position: "relative",
        // Local CSS only — no third-party CDN (SPA CSP img/connect is self).
        background:
          "radial-gradient(1200px 600px at 10% 0%, rgba(24,144,255,0.18), transparent), linear-gradient(160deg, #0f172a 0%, #1e293b 45%, #334155 100%)",
      }}
    >
      <div style={{ position: "absolute", top: 16, right: 16, zIndex: 10 }}>
        <LanguageSwitcher />
      </div>
      <LoginFormPage
        form={form}
        logo={
          <div
            style={{
              width: 44,
              height: 44,
              borderRadius: 10,
              background: token.colorPrimary,
              color: "#fff",
              display: "grid",
              placeItems: "center",
              fontWeight: 800,
              fontSize: 20,
            }}
          >
            F
          </div>
        }
        title="Forge Admin"
        subTitle={t("auth.subtitle")}
        containerStyle={{ background: "rgba(255,255,255,0.92)", backdropFilter: "blur(4px)" }}
        message={
          error ? (
            <div style={{ color: token.colorError, marginBottom: 8 }}>{error}</div>
          ) : (
            <div style={{ color: token.colorTextSecondary, marginBottom: 8 }}>
              {t("auth.hint")}
            </div>
          )
        }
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
          } catch (e) {
            const err = e as Error & { code?: string };
            setError(
              captchaRequired && err.code === "bad_request"
                ? t("auth.captchaInvalid")
                : (err.message ?? t("auth.loginFailed")),
            );
            if (captchaRequired) {
              form.resetFields(["captcha_code"]);
              void loadCaptcha();
            }
          }
        }}
      >
        <ProFormText
          name="username"
          fieldProps={{ size: "large", prefix: <UserOutlined /> }}
          placeholder={t("auth.username")}
          rules={[{ required: true, message: t("auth.usernameRequired") }]}
        />
        <ProFormText.Password
          name="password"
          fieldProps={{ size: "large", prefix: <LockOutlined /> }}
          placeholder={t("auth.password")}
          rules={[{ required: true, message: t("auth.passwordRequired") }]}
        />
        {captchaRequired ? (
          <ProFormText
            name="captcha_code"
            fieldProps={{
              size: "large",
              prefix: <SafetyOutlined />,
              autoComplete: "off",
              addonAfter: challenge ? (
                <img
                  src={`data:image/png;base64,${challenge.image_base64}`}
                  alt={t("auth.captcha")}
                  title={t("auth.captchaRefresh")}
                  onClick={() => void loadCaptcha()}
                  style={{ height: 28, cursor: "pointer", display: "block" }}
                />
              ) : null,
            }}
            placeholder={t("auth.captchaPlaceholder")}
            rules={[{ required: true, message: t("auth.captchaRequired") }]}
          />
        ) : null}
        <ProFormText
          name="entry"
          fieldProps={{ size: "large" }}
          placeholder={t("auth.entry")}
        />
      </LoginFormPage>
    </div>
  );
}
