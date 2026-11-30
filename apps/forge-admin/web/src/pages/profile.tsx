import { Button, Card, Form, Input, Descriptions, message } from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { api } from "../api";

export function ProfilePage() {
  const [me, setMe] = useState<Record<string, unknown> | null>(null);
  const [form] = Form.useForm();
  const { t } = useTranslation();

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
      message.success(t("auth.passwordChanged"));
      form.resetFields();
    } catch (e) {
      message.error((e as Error).message);
    }
  };

  return (
    <div>
      <h2>{t("profile.title")}</h2>
      <Card title={t("profile.info")} style={{ marginBottom: 16 }}>
        {me ? (
          <Descriptions column={1}>
            <Descriptions.Item label="ID">{String(me.id)}</Descriptions.Item>
            <Descriptions.Item label={t("auth.username")}>{String(me.username)}</Descriptions.Item>
            <Descriptions.Item label={t("profile.dept")}>{String(me.dept_id ?? "-")}</Descriptions.Item>
            <Descriptions.Item label={t("profile.roles")}>
              {Array.isArray(me.role_ids) ? me.role_ids.join(", ") : "-"}
            </Descriptions.Item>
          </Descriptions>
        ) : null}
      </Card>
      <Card title={t("auth.changePassword")}>
        <Form form={form} layout="vertical" style={{ maxWidth: 360 }}>
          <Form.Item name="old_password" label={t("auth.oldPassword")} rules={[{ required: true }]}>
            <Input.Password />
          </Form.Item>
          <Form.Item name="new_password" label={t("auth.newPassword")} rules={[{ required: true }]}>
            <Input.Password />
          </Form.Item>
          <Button type="primary" onClick={() => void changePassword()}>
            {t("common.save")}
          </Button>
        </Form>
      </Card>
    </div>
  );
}
