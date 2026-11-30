import { LockOutlined, UserOutlined } from "@ant-design/icons";
import { LoginFormPage, ProFormText } from "@ant-design/pro-components";
import { useLogin } from "@refinedev/core";
import { LanguageSwitcher } from "../i18n/LanguageSwitcher";
import { theme } from "antd";
import { useState } from "react";
import { useTranslation } from "react-i18next";

type LoginVars = { username: string; password: string; entry?: string };

export function LoginPage() {
  const { mutateAsync: login } = useLogin<LoginVars>();
  const [error, setError] = useState<string | null>(null);
  const { token } = theme.useToken();
  const { t } = useTranslation();

  return (
    <div
      style={{
        height: "100vh",
        background: token.colorBgLayout,
        position: "relative",
      }}
    >
      <div style={{ position: "absolute", top: 16, right: 16, zIndex: 10 }}>
        <LanguageSwitcher />
      </div>
      <LoginFormPage
        backgroundImageUrl="https://mdn.alipayobjects.com/huamei_gcee1x/afts/img/A*yAmHQq8g7gUAAAAAAAAAAAAADml6AQ/fmt.webp"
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
            });
          } catch (e) {
            setError((e as Error)?.message ?? t("auth.loginFailed"));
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
        <ProFormText
          name="entry"
          fieldProps={{ size: "large" }}
          placeholder={t("auth.entry")}
        />
      </LoginFormPage>
    </div>
  );
}
