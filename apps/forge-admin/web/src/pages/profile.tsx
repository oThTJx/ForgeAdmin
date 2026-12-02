import { LockOutlined, SafetyCertificateOutlined, UserOutlined } from "@ant-design/icons";
import type { Identity } from "@forge/admin-core";
import { PageContainer } from "@ant-design/pro-components";
import { useLogout } from "@refinedev/core";
import {
  App,
  Avatar,
  Button,
  Card,
  Col,
  Descriptions,
  Form,
  Input,
  Row,
  Space,
  Tag,
  Typography,
} from "antd";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { authApi, client } from "../forge-client";

type PasswordForm = { old_password: string; new_password: string; confirm: string };

export function ProfilePage() {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const { mutate: logout } = useLogout();
  const [me, setMe] = useState<Identity | null>(null);
  const [depts, setDepts] = useState<Record<string, string>>({});
  const [roles, setRoles] = useState<Record<string, string>>({});
  const [saving, setSaving] = useState(false);
  const [form] = Form.useForm<PasswordForm>();

  useEffect(() => {
    void authApi.me(true).then(async (identity) => {
      setMe(identity);
      const [deptRows, roleRows] = await Promise.all([
        client
          .get<{ data: Array<{ id: string; name: string }> }>("/admin/depts?_limit=200")
          .then((body) => body.data ?? [])
          .catch(() => []),
        client
          .get<{ data: Array<{ id: string; name: string }> }>("/admin/roles?_limit=200")
          .then((body) => body.data ?? [])
          .catch(() => []),
      ]);
      setDepts(Object.fromEntries(deptRows.map((row) => [row.id, row.name])));
      setRoles(Object.fromEntries(roleRows.map((row) => [row.id, row.name])));
    });
  }, []);

  const changePassword = async () => {
    const values = await form.validateFields();
    setSaving(true);
    try {
      await authApi.changePassword(values.old_password, values.new_password);
      message.success(t("auth.passwordChanged"));
      form.resetFields();
      logout();
    } catch (error) {
      message.error((error as Error).message);
    } finally {
      setSaving(false);
    }
  };

  const name = String(me?.username ?? "user");
  const roleIds = Array.isArray(me?.role_ids) ? me!.role_ids : [];
  const deptId = me?.dept_id ? String(me.dept_id) : "";

  return (
    <PageContainer header={{ title: t("profile.title") }}>
      <Row gutter={[16, 16]}>
        <Col xs={24} lg={10}>
          <Card variant="borderless" className="fa-card fa-profile-card">
            <Space size={16} align="start">
              <Avatar size={64} icon={<UserOutlined />} className="fa-avatar" />
              <div>
                <Typography.Title level={4} style={{ margin: 0 }}>
                  {name}
                </Typography.Title>
                <Space size={6} wrap style={{ marginTop: 8 }}>
                  <Tag color="blue">{me?.status === "disabled" ? t("users.disabled") : t("users.active")}</Tag>
                  {deptId ? <Tag>{depts[deptId] ?? deptId}</Tag> : null}
                  {roleIds.map((id) => (
                    <Tag key={id} color="geekblue">
                      {roles[id] ?? id}
                    </Tag>
                  ))}
                </Space>
              </div>
            </Space>
            <Descriptions column={1} style={{ marginTop: 24 }} size="small">
              <Descriptions.Item label="ID">{me?.id ?? "-"}</Descriptions.Item>
              <Descriptions.Item label={t("auth.username")}>{name}</Descriptions.Item>
              <Descriptions.Item label={t("profile.dept")}>
                {deptId ? (depts[deptId] ?? deptId) : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("profile.roles")}>
                {roleIds.length ? roleIds.map((id) => roles[id] ?? id).join(", ") : "-"}
              </Descriptions.Item>
              <Descriptions.Item label={t("layout.language")}>{me?.locale ?? "-"}</Descriptions.Item>
            </Descriptions>
          </Card>
        </Col>
        <Col xs={24} lg={14}>
          <Card
            variant="borderless"
            className="fa-card"
            title={
              <Space>
                <SafetyCertificateOutlined />
                {t("profile.security")}
              </Space>
            }
          >
            <Typography.Paragraph type="secondary">{t("profile.changeHint")}</Typography.Paragraph>
            <Form<PasswordForm> form={form} layout="vertical" style={{ maxWidth: 420 }}>
              <Form.Item
                name="old_password"
                label={t("auth.oldPassword")}
                rules={[{ required: true, message: t("auth.passwordRequired") }]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="current-password" />
              </Form.Item>
              <Form.Item
                name="new_password"
                label={t("auth.newPassword")}
                rules={[
                  { required: true, message: t("auth.passwordRequired") },
                  { min: 8, message: t("users.passwordRule") },
                ]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Form.Item
                name="confirm"
                label={t("common.confirm")}
                dependencies={["new_password"]}
                rules={[
                  { required: true, message: t("auth.passwordRequired") },
                  ({ getFieldValue }) => ({
                    validator(_, value) {
                      if (!value || getFieldValue("new_password") === value) return Promise.resolve();
                      return Promise.reject(new Error(t("errors.bad_request")));
                    },
                  }),
                ]}
              >
                <Input.Password prefix={<LockOutlined />} autoComplete="new-password" />
              </Form.Item>
              <Button type="primary" loading={saving} onClick={() => void changePassword()}>
                {t("auth.changePassword")}
              </Button>
            </Form>
          </Card>
        </Col>
      </Row>
    </PageContainer>
  );
}
