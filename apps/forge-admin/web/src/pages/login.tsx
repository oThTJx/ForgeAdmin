import {
  LockOutlined,
  SafetyCertificateOutlined,
  SafetyOutlined,
  ThunderboltOutlined,
  UserOutlined,
} from "@ant-design/icons";
import { useLogin } from "@refinedev/core";
import { Alert, Button, Form, Input, Modal, Typography } from "antd";
import { useCallback, useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  SliderCaptcha,
  type SliderCaptchaChallenge,
} from "../components/SliderCaptcha";
import { hasSessionHint } from "../admin/auth/session-hint";
import { authApi, client } from "../forge-client";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";
// hasSessionHint: bounce already-signed browsers to the app without probing /auth/me here.

type LoginVars = {
  username: string;
  password: string;
  entry?: string;
  captcha_id?: string;
  captcha_code?: string;
};

type FormValues = {
  username: string;
  password: string;
  entry?: string;
};

export function LoginPage() {
  const { mutateAsync: login, isPending } = useLogin<LoginVars>();
  const { t } = useTranslation();
  const [error, setError] = useState<string | null>(null);
  const [captchaRequired, setCaptchaRequired] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [challenge, setChallenge] = useState<SliderCaptchaChallenge | null>(null);
  const [captchaLoading, setCaptchaLoading] = useState(false);
  const [sliderReset, setSliderReset] = useState(0);
  const [advanced, setAdvanced] = useState(false);
  const [mfaOpen, setMfaOpen] = useState(false);
  const [mfaPending, setMfaPending] = useState<string | null>(null);
  const [mfaCode, setMfaCode] = useState("");
  const [mfaMode, setMfaMode] = useState<"totp" | "recovery">("totp");
  const [mfaBusy, setMfaBusy] = useState(false);
  const [form] = Form.useForm<FormValues>();
  const pendingRef = useRef<FormValues | null>(null);
  const loggingIn = useRef(false);

  const loadCaptcha = useCallback(async () => {
    setCaptchaLoading(true);
    setChallenge(null);
    try {
      const next = await client.get<SliderCaptchaChallenge>("/auth/captcha");
      setChallenge(next);
      setSliderReset((n) => n + 1);
    } catch (err) {
      setError((err as Error).message);
      setModalOpen(false);
    } finally {
      setCaptchaLoading(false);
    }
  }, []);

  useEffect(() => {
    document.title = t("auth.documentTitle");
  }, [t]);

  useEffect(() => {
    let cancelled = false;
    void client
      .get<{ captcha_required: boolean }>("/auth/login-config")
      .then((config) => {
        if (!cancelled) setCaptchaRequired(config.captcha_required);
      })
      .catch(() => {
        /* config is advisory */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  // Previously signed-in on this browser → enter the app. Cookie is verified by
  // Authenticated check there (not on this page), so cold guests never hit /auth/me.
  useEffect(() => {
    if (!hasSessionHint()) return;
    const params = new URLSearchParams(window.location.search);
    const to = params.get("to");
    const target =
      to && to.startsWith("/") && !to.startsWith("//") ? to : "/dashboard";
    window.location.replace(target);
  }, []);

  const finishAfterSession = useCallback(async () => {
    const params = new URLSearchParams(window.location.search);
    const to = params.get("to");
    const target =
      to && to.startsWith("/") && !to.startsWith("//") ? to : "/dashboard";
    window.location.assign(target);
  }, []);

  const submitLogin = useCallback(
    async (values: FormValues, ticket?: string | null) => {
      if (loggingIn.current) return;
      loggingIn.current = true;
      setError(null);
      try {
        await login({
          username: String(values.username),
          password: String(values.password),
          entry: values.entry ? String(values.entry) : "admin",
          captcha_id: ticket ?? undefined,
          captcha_code: ticket ? "PASS" : undefined,
        });
      } catch (err) {
        const failure = err as Error & {
          code?: string;
          pending_token?: string;
        };
        if (failure.code === "mfa_required" && failure.pending_token) {
          setMfaPending(failure.pending_token);
          setMfaCode("");
          setMfaMode("totp");
          setMfaOpen(true);
          return;
        }
        setError(
          captchaRequired && failure.code === "bad_request"
            ? t("auth.captchaInvalid")
            : (failure.message ?? t("auth.loginFailed")),
        );
      } finally {
        loggingIn.current = false;
        pendingRef.current = null;
      }
    },
    [captchaRequired, login, t],
  );

  const submitMfa = useCallback(async () => {
    if (!mfaPending || !mfaCode.trim()) return;
    setMfaBusy(true);
    setError(null);
    try {
      await authApi.mfaChallenge({
        pending_token: mfaPending,
        ...(mfaMode === "recovery"
          ? { recovery_code: mfaCode.trim() }
          : { code: mfaCode.trim() }),
      });
      setMfaOpen(false);
      await finishAfterSession();
    } catch (err) {
      setError((err as Error).message ?? t("auth.mfaInvalid"));
    } finally {
      setMfaBusy(false);
    }
  }, [finishAfterSession, mfaCode, mfaMode, mfaPending, t]);

  const openCaptchaModal = useCallback(
    (values: FormValues) => {
      pendingRef.current = values;
      setModalOpen(true);
      void loadCaptcha();
    },
    [loadCaptcha],
  );

  const closeCaptchaModal = useCallback(() => {
    setModalOpen(false);
    setChallenge(null);
    pendingRef.current = null;
  }, []);

  return (
    <div className="fa-login">
      <section className="fa-login-brand">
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
              <ThunderboltOutlined /> {t("auth.featureServer")}
            </li>
            <li>
              <SafetyOutlined /> {t("auth.featureAuth")}
            </li>
            <li>
              <SafetyCertificateOutlined /> {t("auth.featureSession")}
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
          <div className="fa-login-mobile-brand">
            <strong>Forge Admin</strong>
            <p>{t("auth.brandTagline")}</p>
          </div>
          <Typography.Title level={2} style={{ marginBottom: 4 }}>
            {t("auth.signInTitle")}
          </Typography.Title>
          <Typography.Paragraph type="secondary" style={{ marginBottom: 24 }}>
            {t("auth.signInSubtitle")}
          </Typography.Paragraph>

          {error ? (
            <Alert
              type="error"
              showIcon
              message={error}
              style={{ marginBottom: 16 }}
              closable
              onClose={() => setError(null)}
            />
          ) : null}

          <Form
            form={form}
            layout="vertical"
            requiredMark={false}
            onFinish={(values) => {
              if (captchaRequired) {
                openCaptchaModal(values);
                return;
              }
              void submitLogin(values);
            }}
          >
            <Form.Item
              name="username"
              label={t("auth.username")}
              rules={[{ required: true, message: t("auth.usernameRequired") }]}
            >
              <Input
                size="large"
                prefix={<UserOutlined />}
                autoComplete="username"
                autoFocus
              />
            </Form.Item>
            <Form.Item
              name="password"
              label={t("auth.password")}
              rules={[{ required: true, message: t("auth.passwordRequired") }]}
            >
              <Input.Password
                size="large"
                prefix={<LockOutlined />}
                autoComplete="current-password"
              />
            </Form.Item>
            <button
              type="button"
              className="fa-login-advanced"
              onClick={() => setAdvanced((value) => !value)}
            >
              {advanced ? t("auth.entryHide") : t("auth.entryShow")}
            </button>
            {advanced ? (
              <Form.Item name="entry" label={t("auth.entry")} extra={t("auth.entryHint")}>
                <Input size="large" placeholder="admin" />
              </Form.Item>
            ) : null}
            <Button
              type="primary"
              size="large"
              block
              htmlType="submit"
              loading={isPending || modalOpen}
            >
              {t("auth.login")}
            </Button>
          </Form>

          <div className="fa-login-foot">
            <SafetyCertificateOutlined /> {t("auth.secure")}
          </div>
        </div>
      </section>

      <Modal
        open={modalOpen}
        title={t("auth.captchaModalTitle")}
        footer={null}
        centered
        destroyOnHidden
        maskClosable={!isPending}
        keyboard={!isPending}
        width={400}
        className="fa-slider-captcha-modal"
        onCancel={closeCaptchaModal}
      >
        <p className="fa-slider-captcha-modal-desc">{t("auth.captchaOverlay")}</p>
        <SliderCaptcha
          challenge={challenge}
          disabled={isPending}
          loading={captchaLoading}
          resetKey={sliderReset}
          onRefresh={() => void loadCaptcha()}
          onPassed={(ticket) => {
            const values = pendingRef.current;
            window.setTimeout(() => {
              setModalOpen(false);
              setChallenge(null);
              if (values) void submitLogin(values, ticket);
            }, 420);
          }}
        />
      </Modal>

      <Modal
        open={mfaOpen}
        title={t("auth.mfaTitle")}
        okText={t("auth.mfaVerify")}
        confirmLoading={mfaBusy}
        onOk={() => void submitMfa()}
        onCancel={() => {
          setMfaOpen(false);
          setMfaPending(null);
        }}
        destroyOnHidden
      >
        <Typography.Paragraph type="secondary">
          {mfaMode === "recovery" ? t("auth.mfaRecoveryHint") : t("auth.mfaHint")}
        </Typography.Paragraph>
        <Input
          size="large"
          value={mfaCode}
          onChange={(e) => setMfaCode(e.target.value)}
          placeholder={mfaMode === "recovery" ? t("auth.mfaRecoveryCode") : t("auth.mfaCode")}
          autoComplete="one-time-code"
          onPressEnter={() => void submitMfa()}
        />
        <Button
          type="link"
          style={{ paddingLeft: 0, marginTop: 8 }}
          onClick={() => {
            setMfaMode((mode) => (mode === "totp" ? "recovery" : "totp"));
            setMfaCode("");
          }}
        >
          {mfaMode === "totp" ? t("auth.mfaUseRecovery") : t("auth.mfaUseTotp")}
        </Button>
      </Modal>
    </div>
  );
}
