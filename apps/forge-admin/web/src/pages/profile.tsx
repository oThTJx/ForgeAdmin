import { Button, Card, Form, Input, Descriptions, message } from "antd";
import { useEffect, useState } from "react";
import { api } from "../api";

export function ProfilePage() {
  const [me, setMe] = useState<Record<string, unknown> | null>(null);
  const [form] = Form.useForm();

  useEffect(() => {
    void api<Record<string, unknown>>("/auth/me").then(setMe);
  }, []);

  const changePassword = async () => {
    const values = await form.validateFields();
    try {
      await api("/auth/change-password", {
        method: "POST",
        body: JSON.stringify(values),
      });
      message.success("密码已修改，请重新登录");
      form.resetFields();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <h2>个人中心</h2>
      <Card title="资料" style={{ marginBottom: 16 }}>
        {me ? (
          <Descriptions column={1}>
            <Descriptions.Item label="ID">{String(me.id)}</Descriptions.Item>
            <Descriptions.Item label="用户名">{String(me.username)}</Descriptions.Item>
            <Descriptions.Item label="部门">{String(me.dept_id ?? "-")}</Descriptions.Item>
            <Descriptions.Item label="角色">
              {Array.isArray(me.role_ids) ? me.role_ids.join(", ") : "-"}
            </Descriptions.Item>
          </Descriptions>
        ) : null}
      </Card>
      <Card title="修改密码">
        <Form form={form} layout="vertical" style={{ maxWidth: 360 }}>
          <Form.Item name="old_password" label="旧密码" rules={[{ required: true }]}>
            <Input.Password />
          </Form.Item>
          <Form.Item name="new_password" label="新密码" rules={[{ required: true }]}>
            <Input.Password />
          </Form.Item>
          <Button type="primary" onClick={() => void changePassword()}>
            保存
          </Button>
        </Form>
      </Card>
    </div>
  );
}
