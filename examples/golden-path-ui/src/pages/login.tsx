import { useLogin } from "@refinedev/core";
import { Alert, Button, Form, Input, Select, Typography } from "antd";
import { useState } from "react";

type LoginVars = {
  username: string;
  password: string;
  entry?: string;
};

export function LoginPage() {
  const { mutate: login, isLoading } = useLogin<LoginVars>();
  const [error, setError] = useState<string | null>(null);

  return (
    <div className="login-shell">
      <div className="login-card">
        <span className="brand-mark">Forge</span>
        <h1>Admin</h1>
        <p className="hint">
          对接 golden-path API。notes 资源要求 entry 为{" "}
          <code>console-a</code> 或 <code>admin</code>。
        </p>

        {error ? (
          <Alert
            type="error"
            showIcon
            message={error}
            style={{ marginBottom: 16 }}
          />
        ) : null}

        <Form
          layout="vertical"
          requiredMark={false}
          initialValues={{
            username: "alice",
            password: "alice",
            entry: "console-a",
          }}
          onFinish={(values) => {
            setError(null);
            login(values, {
              onError: (e) => {
                setError(e?.message ?? "登录失败");
              },
            });
          }}
        >
          <Form.Item
            label="用户名"
            name="username"
            rules={[{ required: true, message: "请输入用户名" }]}
          >
            <Input autoComplete="username" size="large" />
          </Form.Item>
          <Form.Item
            label="密码"
            name="password"
            rules={[{ required: true, message: "请输入密码" }]}
          >
            <Input.Password autoComplete="current-password" size="large" />
          </Form.Item>
          <Form.Item label="入口 entry" name="entry">
            <Select
              size="large"
              allowClear
              options={[
                { value: "console-a", label: "console-a（业务入口）" },
                { value: "admin", label: "admin（运维入口）" },
              ]}
              placeholder="可选"
            />
          </Form.Item>
          <Button
            type="primary"
            htmlType="submit"
            size="large"
            block
            loading={isLoading}
          >
            登录
          </Button>
        </Form>

        <div className="login-accounts">
          <Typography.Text>
            试用账号（密码同名）：
            <br />
            <code>alice</code> + console-a → 仅 east notes
            <br />
            <code>bob</code> + console-a → 只读 west
            <br />
            <code>ops</code> + admin → 全量 + 审计
          </Typography.Text>
        </div>
      </div>
    </div>
  );
}
