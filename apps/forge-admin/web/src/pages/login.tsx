import { LockOutlined, UserOutlined } from "@ant-design/icons";
import { LoginFormPage, ProFormText } from "@ant-design/pro-components";
import { useLogin } from "@refinedev/core";
import { theme } from "antd";
import { useState } from "react";

type LoginVars = { username: string; password: string; entry?: string };

export function LoginPage() {
  const { mutateAsync: login } = useLogin<LoginVars>();
  const [error, setError] = useState<string | null>(null);
  const { token } = theme.useToken();

  return (
    <div style={{ height: "100vh", background: token.colorBgLayout }}>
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
        subTitle="插件化中后台 · Ant Design Pro 壳"
        containerStyle={{ background: "rgba(255,255,255,0.92)", backdropFilter: "blur(4px)" }}
        message={
          error ? (
            <div style={{ color: token.colorError, marginBottom: 8 }}>{error}</div>
          ) : (
            <div style={{ color: token.colorTextSecondary, marginBottom: 8 }}>
              默认 admin / admin123，入口 admin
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
            setError((e as Error)?.message ?? "登录失败");
          }
        }}
      >
        <ProFormText
          name="username"
          fieldProps={{ size: "large", prefix: <UserOutlined /> }}
          placeholder="用户名"
          initialValue="admin"
          rules={[{ required: true, message: "请输入用户名" }]}
        />
        <ProFormText.Password
          name="password"
          fieldProps={{ size: "large", prefix: <LockOutlined /> }}
          placeholder="密码"
          initialValue="admin123"
          rules={[{ required: true, message: "请输入密码" }]}
        />
        <ProFormText
          name="entry"
          fieldProps={{ size: "large" }}
          placeholder="入口 entry"
          initialValue="admin"
        />
      </LoginFormPage>
    </div>
  );
}
